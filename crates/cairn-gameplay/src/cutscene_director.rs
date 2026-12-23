//! Cutscene director for evaluating camera cuts/blends, subtitle cues,
//! fade tracks, and event triggers over playback time.

use glam::{Mat3, Quat, Vec3};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;

/// Easing curve used for camera blends, camera moves, and fade interpolation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum CutsceneEasing {
    /// Constant-rate linear interpolation.
    #[default]
    Linear,
    /// Slow start, accelerating toward the end (quadratic).
    EaseIn,
    /// Fast start, decelerating toward the end (quadratic).
    EaseOut,
    /// Slow start and end, faster middle (quadratic).
    EaseInOut,
    /// Cubic Hermite smoothstep interpolation (`t * t * (3 - 2 * t)`).
    SmoothStep,
    /// Holds the start value until `t >= 1.0`, then snaps to the end value.
    Hold,
}

impl CutsceneEasing {
    /// Evaluates the easing curve for a normalized parameter `t`, clamped to `[0.0, 1.0]`.
    #[must_use]
    pub fn sample(self, t: f32) -> f32 {
        let u = t.clamp(0.0, 1.0);
        match self {
            Self::Linear => u,
            Self::EaseIn => u * u,
            Self::EaseOut => 1.0 - (1.0 - u) * (1.0 - u),
            Self::EaseInOut => {
                if u < 0.5 {
                    2.0 * u * u
                } else {
                    1.0 - (-2.0 * u + 2.0).powi(2) * 0.5
                }
            }
            Self::SmoothStep => u * u * (3.0 - 2.0 * u),
            Self::Hold => {
                if u >= 1.0 {
                    1.0
                } else {
                    0.0
                }
            }
        }
    }
}

/// Camera transform and lens parameters for a cutscene shot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CameraShot {
    /// World-space camera position.
    pub position: Vec3,
    /// World-space camera orientation (right-handed, `-Z` forward, `+Y` up).
    pub rotation: Quat,
    /// Vertical field of view in degrees.
    pub fov_degrees: f32,
    /// Additional Dutch-angle roll in degrees.
    pub roll_degrees: f32,
    /// Near clipping plane distance.
    pub near_clip: f32,
    /// Far clipping plane distance.
    pub far_clip: f32,
    /// Depth-of-field focus distance.
    pub focus_distance: f32,
}

impl Default for CameraShot {
    fn default() -> Self {
        Self {
            position: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            fov_degrees: 60.0,
            roll_degrees: 0.0,
            near_clip: 0.1,
            far_clip: 1000.0,
            focus_distance: 10.0,
        }
    }
}

impl CameraShot {
    /// Builds a camera shot positioned at `position` looking toward `target` with world `up`.
    #[must_use]
    pub fn look_at(position: Vec3, target: Vec3, up: Vec3, fov_degrees: f32) -> Self {
        let forward = (target - position).normalize_or_zero();
        let rotation = if forward.length_squared() <= f32::EPSILON {
            Quat::IDENTITY
        } else {
            let up_dir = up.normalize_or(Vec3::Y);
            let right = forward.cross(up_dir).normalize_or(Vec3::X);
            let ortho_up = right.cross(forward).normalize_or(Vec3::Y);
            Quat::from_mat3(&Mat3::from_cols(right, ortho_up, -forward)).normalize()
        };

        Self {
            position,
            rotation,
            fov_degrees,
            ..Self::default()
        }
    }

    /// Interpolates between `self` and `other` by `t` (clamped to `[0.0, 1.0]`).
    #[must_use]
    pub fn lerp(&self, other: &Self, t: f32) -> Self {
        let u = t.clamp(0.0, 1.0);
        let a_rot = self.rotation.normalize();
        let b_rot = other.rotation.normalize();
        Self {
            position: self.position.lerp(other.position, u),
            rotation: a_rot.slerp(b_rot, u).normalize(),
            fov_degrees: lerp_f32(self.fov_degrees, other.fov_degrees, u),
            roll_degrees: lerp_f32(self.roll_degrees, other.roll_degrees, u),
            near_clip: lerp_f32(self.near_clip, other.near_clip, u),
            far_clip: lerp_f32(self.far_clip, other.far_clip, u),
            focus_distance: lerp_f32(self.focus_distance, other.focus_distance, u),
        }
    }
}

/// A camera cut or animated camera shot placed on the cutscene timeline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CameraCut {
    /// Unique identifier for this cut.
    pub id: String,
    /// Timeline start time in seconds.
    pub start_time: f32,
    /// Duration of the shot in seconds. A duration of `0.0` acts as an instantaneous cut.
    pub duration: f32,
    /// Starting camera state of the shot.
    pub shot: CameraShot,
    /// Optional ending camera state interpolated over `duration`.
    pub end_shot: Option<CameraShot>,
    /// Easing used for the internal camera move between `shot` and `end_shot`.
    pub move_easing: CutsceneEasing,
    /// Duration in seconds to blend in from the previous cut (`0.0` for a hard cut).
    pub blend_in_duration: f32,
    /// Easing used when blending in from the previous cut.
    pub blend_in_easing: CutsceneEasing,
}

impl CameraCut {
    /// Creates a hard camera cut with a static shot.
    #[must_use]
    pub fn hard_cut(
        id: impl Into<String>,
        start_time: f32,
        duration: f32,
        shot: CameraShot,
    ) -> Self {
        Self {
            id: id.into(),
            start_time: start_time.max(0.0),
            duration: duration.max(0.0),
            shot,
            end_shot: None,
            move_easing: CutsceneEasing::Linear,
            blend_in_duration: 0.0,
            blend_in_easing: CutsceneEasing::SmoothStep,
        }
    }

    /// Creates a camera cut that blends in from the previous shot over `blend_in_duration`.
    #[must_use]
    pub fn with_blend_in(mut self, blend_in_duration: f32, easing: CutsceneEasing) -> Self {
        self.blend_in_duration = blend_in_duration.max(0.0);
        self.blend_in_easing = easing;
        self
    }

    /// Adds an animated camera move from `shot` to `end_shot` across the cut's duration.
    #[must_use]
    pub fn with_camera_move(mut self, end_shot: CameraShot, easing: CutsceneEasing) -> Self {
        self.end_shot = Some(end_shot);
        self.move_easing = easing;
        self
    }

    /// End timestamp of this camera cut in seconds.
    #[must_use]
    pub fn end_time(&self) -> f32 {
        self.start_time + self.duration.max(0.0)
    }

    /// Evaluates this cut's camera state at `time`, ignoring any incoming blend.
    #[must_use]
    pub fn sample_shot(&self, time: f32) -> CameraShot {
        let Some(ref end_shot) = self.end_shot else {
            return self.shot.clone();
        };
        if self.duration <= 0.0 {
            return if time >= self.start_time {
                end_shot.clone()
            } else {
                self.shot.clone()
            };
        }
        let raw_t = ((time - self.start_time) / self.duration).clamp(0.0, 1.0);
        let eased_t = self.move_easing.sample(raw_t);
        self.shot.lerp(end_shot, eased_t)
    }
}

/// A timed subtitle cue on the cutscene timeline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SubtitleCue {
    /// Unique identifier for this cue.
    pub id: String,
    /// Optional speaker label displayed with the subtitle.
    pub speaker: Option<String>,
    /// Subtitle text content.
    pub text: String,
    /// Optional localization lookup key.
    pub localization_key: Option<String>,
    /// Start time in seconds.
    pub start_time: f32,
    /// Display duration in seconds.
    pub duration: f32,
    /// Fade-in duration in seconds at the beginning of the cue.
    pub fade_in: f32,
    /// Fade-out duration in seconds at the end of the cue.
    pub fade_out: f32,
}

impl SubtitleCue {
    /// Creates a subtitle cue with no fade in/out.
    #[must_use]
    pub fn new(
        id: impl Into<String>,
        text: impl Into<String>,
        start_time: f32,
        duration: f32,
    ) -> Self {
        Self {
            id: id.into(),
            speaker: None,
            text: text.into(),
            localization_key: None,
            start_time: start_time.max(0.0),
            duration: duration.max(0.0),
            fade_in: 0.0,
            fade_out: 0.0,
        }
    }

    /// Assigns a speaker name to this subtitle cue.
    #[must_use]
    pub fn with_speaker(mut self, speaker: impl Into<String>) -> Self {
        self.speaker = Some(speaker.into());
        self
    }

    /// Assigns a localization key to this subtitle cue.
    #[must_use]
    pub fn with_localization_key(mut self, key: impl Into<String>) -> Self {
        self.localization_key = Some(key.into());
        self
    }

    /// Configures fade-in and fade-out durations in seconds.
    #[must_use]
    pub fn with_fades(mut self, fade_in: f32, fade_out: f32) -> Self {
        self.fade_in = fade_in.max(0.0);
        self.fade_out = fade_out.max(0.0);
        self
    }

    /// End timestamp of this subtitle cue in seconds.
    #[must_use]
    pub fn end_time(&self) -> f32 {
        self.start_time + self.duration.max(0.0)
    }

    /// Returns `true` if the cue is active at `time` (`[start_time, end_time)`).
    #[must_use]
    pub fn is_active_at(&self, time: f32) -> bool {
        self.duration > 0.0 && time >= self.start_time && time < self.end_time()
    }

    /// Evaluates the subtitle opacity in `[0.0, 1.0]` at `time`.
    #[must_use]
    pub fn opacity_at(&self, time: f32) -> f32 {
        if !self.is_active_at(time) {
            return 0.0;
        }
        let elapsed = time - self.start_time;
        let remaining = self.end_time() - time;

        let in_alpha = if self.fade_in > 0.0 {
            (elapsed / self.fade_in).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let out_alpha = if self.fade_out > 0.0 {
            (remaining / self.fade_out).clamp(0.0, 1.0)
        } else {
            1.0
        };
        in_alpha.min(out_alpha)
    }
}

/// Active subtitle state sampled at a cutscene timestamp.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActiveSubtitle {
    /// Cue identifier.
    pub id: String,
    /// Optional speaker name.
    pub speaker: Option<String>,
    /// Subtitle text content.
    pub text: String,
    /// Optional localization key.
    pub localization_key: Option<String>,
    /// Computed opacity in `[0.0, 1.0]`.
    pub opacity: f32,
    /// Elapsed seconds since cue start.
    pub elapsed: f32,
    /// Total duration of the cue in seconds.
    pub duration: f32,
    /// Normalized cue progress in `[0.0, 1.0]`.
    pub progress: f32,
}

/// A single keyframe on a screen fade track.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FadeKeyframe {
    /// Timestamp in seconds.
    pub time: f32,
    /// Fade opacity in `[0.0, 1.0]` (`0.0` = transparent, `1.0` = opaque).
    pub alpha: f32,
    /// RGB fade color with components in `[0.0, 1.0]`.
    pub color: [f32; 3],
    /// Easing applied from this keyframe toward the next keyframe.
    pub easing: CutsceneEasing,
}

impl FadeKeyframe {
    /// Creates a fade keyframe with clamped `time`, `alpha`, and `color`.
    #[must_use]
    pub fn new(time: f32, alpha: f32, color: [f32; 3], easing: CutsceneEasing) -> Self {
        Self {
            time: time.max(0.0),
            alpha: alpha.clamp(0.0, 1.0),
            color: [
                color[0].clamp(0.0, 1.0),
                color[1].clamp(0.0, 1.0),
                color[2].clamp(0.0, 1.0),
            ],
            easing,
        }
    }

    /// Creates a black fade keyframe at `time` with the given `alpha`.
    #[must_use]
    pub fn black(time: f32, alpha: f32, easing: CutsceneEasing) -> Self {
        Self::new(time, alpha, [0.0, 0.0, 0.0], easing)
    }
}

/// Evaluated screen fade overlay state.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FadeState {
    /// Opacity in `[0.0, 1.0]`.
    pub alpha: f32,
    /// RGB color in `[0.0, 1.0]`.
    pub color: [f32; 3],
}

impl Default for FadeState {
    fn default() -> Self {
        Self {
            alpha: 0.0,
            color: [0.0, 0.0, 0.0],
        }
    }
}

/// Keyframed screen fade track (e.g. fade from black, cross-flash to white).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FadeTrack {
    /// Keyframes kept sorted by timestamp.
    pub keyframes: Vec<FadeKeyframe>,
}

impl FadeTrack {
    /// Adds a keyframe and keeps the track sorted by timestamp.
    pub fn add_keyframe(&mut self, keyframe: FadeKeyframe) {
        self.keyframes.push(keyframe);
        self.sort();
    }

    /// Sorts keyframes in ascending timestamp order.
    pub fn sort(&mut self) {
        self.keyframes.sort_by(|a, b| a.time.total_cmp(&b.time));
    }

    /// Evaluates the fade state at `time`.
    #[must_use]
    pub fn evaluate(&self, time: f32) -> FadeState {
        let Some(first) = self.keyframes.first() else {
            return FadeState::default();
        };
        if time <= first.time {
            return FadeState {
                alpha: first.alpha,
                color: first.color,
            };
        }
        let Some(last) = self.keyframes.last() else {
            return FadeState::default();
        };
        if time >= last.time {
            return FadeState {
                alpha: last.alpha,
                color: last.color,
            };
        }

        for pair in self.keyframes.windows(2) {
            let a = &pair[0];
            let b = &pair[1];
            if time >= a.time && time <= b.time {
                let span = b.time - a.time;
                if span <= 0.0 {
                    return FadeState {
                        alpha: b.alpha,
                        color: b.color,
                    };
                }
                let raw_t = ((time - a.time) / span).clamp(0.0, 1.0);
                let t = a.easing.sample(raw_t);
                return FadeState {
                    alpha: lerp_f32(a.alpha, b.alpha, t),
                    color: [
                        lerp_f32(a.color[0], b.color[0], t),
                        lerp_f32(a.color[1], b.color[1], t),
                        lerp_f32(a.color[2], b.color[2], t),
                    ],
                };
            }
        }

        FadeState {
            alpha: last.alpha,
            color: last.color,
        }
    }
}

/// A named event trigger placed at a timestamp on the cutscene timeline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CutsceneEvent {
    /// Unique identifier for this event trigger.
    pub id: String,
    /// Timestamp in seconds when the event fires.
    pub time: f32,
    /// Event name/type consumed by gameplay or scripting systems.
    pub name: String,
    /// Arbitrary JSON payload associated with the event.
    pub payload: Value,
    /// If `true`, the event fires at most once per playback session (even when looping).
    pub fire_once: bool,
}

impl CutsceneEvent {
    /// Creates a new cutscene event trigger with an empty null payload.
    #[must_use]
    pub fn new(id: impl Into<String>, time: f32, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            time: time.max(0.0),
            name: name.into(),
            payload: Value::Null,
            fire_once: false,
        }
    }

    /// Attaches a JSON payload to this event.
    #[must_use]
    pub fn with_payload(mut self, payload: Value) -> Self {
        self.payload = payload;
        self
    }

    /// Marks whether this event should fire at most once per playback session.
    #[must_use]
    pub fn with_fire_once(mut self, fire_once: bool) -> Self {
        self.fire_once = fire_once;
        self
    }
}

/// Event emitted by [`CutsceneDirector`] when playback crosses a trigger timestamp.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TriggeredEvent {
    /// Event trigger identifier.
    pub id: String,
    /// Scheduled timestamp of the event.
    pub time: f32,
    /// Event name.
    pub name: String,
    /// Event payload.
    pub payload: Value,
}

impl From<&CutsceneEvent> for TriggeredEvent {
    fn from(event: &CutsceneEvent) -> Self {
        Self {
            id: event.id.clone(),
            time: event.time,
            name: event.name.clone(),
            payload: event.payload.clone(),
        }
    }
}

/// Serializable definition of a complete cutscene sequence.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CutsceneSequence {
    /// Unique identifier for this sequence.
    pub id: String,
    /// Human-readable display name.
    pub name: String,
    /// Total duration of the cutscene in seconds.
    pub duration: f32,
    /// Whether playback wraps around after reaching `duration`.
    pub looping: bool,
    /// Whether the user/gameplay is allowed to skip this cutscene.
    pub skippable: bool,
    /// Ordered list of camera cuts/shots.
    pub camera_cuts: Vec<CameraCut>,
    /// Subtitle cue track.
    pub subtitles: Vec<SubtitleCue>,
    /// Screen fade track.
    pub fade_track: FadeTrack,
    /// Event trigger track.
    pub events: Vec<CutsceneEvent>,
}

impl CutsceneSequence {
    /// Creates an empty cutscene sequence.
    #[must_use]
    pub fn new(id: impl Into<String>, name: impl Into<String>, duration: f32) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            duration: duration.max(0.0),
            looping: false,
            skippable: true,
            camera_cuts: Vec::new(),
            subtitles: Vec::new(),
            fade_track: FadeTrack::default(),
            events: Vec::new(),
        }
    }

    /// Adds a camera cut and keeps the camera track sorted by start time.
    pub fn add_camera_cut(&mut self, cut: CameraCut) {
        self.camera_cuts.push(cut);
        self.camera_cuts
            .sort_by(|a, b| a.start_time.total_cmp(&b.start_time));
    }

    /// Adds a subtitle cue and keeps subtitles sorted by start time.
    pub fn add_subtitle(&mut self, cue: SubtitleCue) {
        self.subtitles.push(cue);
        self.subtitles
            .sort_by(|a, b| a.start_time.total_cmp(&b.start_time));
    }

    /// Adds a fade keyframe and keeps the fade track sorted by timestamp.
    pub fn add_fade_keyframe(&mut self, keyframe: FadeKeyframe) {
        self.fade_track.add_keyframe(keyframe);
    }

    /// Adds an event trigger and keeps events sorted by timestamp.
    pub fn add_event(&mut self, event: CutsceneEvent) {
        self.events.push(event);
        self.events.sort_by(|a, b| a.time.total_cmp(&b.time));
    }

    /// Sorts all tracks chronologically (useful after deserialization or bulk mutation).
    pub fn sort_tracks(&mut self) {
        self.camera_cuts
            .sort_by(|a, b| a.start_time.total_cmp(&b.start_time));
        self.subtitles
            .sort_by(|a, b| a.start_time.total_cmp(&b.start_time));
        self.fade_track.sort();
        self.events.sort_by(|a, b| a.time.total_cmp(&b.time));
    }

    /// Computes the latest end timestamp across all tracks and updates `self.duration` if larger.
    pub fn auto_duration(&mut self) -> f32 {
        let mut max_time = self.duration.max(0.0);
        for cut in &self.camera_cuts {
            max_time = max_time.max(cut.end_time());
        }
        for cue in &self.subtitles {
            max_time = max_time.max(cue.end_time());
        }
        for keyframe in &self.fade_track.keyframes {
            max_time = max_time.max(keyframe.time);
        }
        for event in &self.events {
            max_time = max_time.max(event.time);
        }
        self.duration = max_time;
        max_time
    }

    /// Serializes this sequence to a pretty-printed JSON string.
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    /// Deserializes a sequence from JSON and sorts all tracks chronologically.
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        let mut sequence: Self = serde_json::from_str(json)?;
        sequence.sort_tracks();
        Ok(sequence)
    }
}

/// Playback lifecycle state of a [`CutsceneDirector`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PlaybackState {
    /// Stopped at time `0.0`.
    #[default]
    Stopped,
    /// Actively advancing over time.
    Playing,
    /// Paused at the current timestamp.
    Paused,
    /// Reached the end of a non-looping sequence (or skipped).
    Finished,
}

/// Evaluated snapshot of a cutscene at a specific point in time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CutsceneFrame {
    /// Playback timestamp in seconds.
    pub time: f32,
    /// Total sequence duration in seconds.
    pub duration: f32,
    /// Normalized progress in `[0.0, 1.0]`.
    pub progress: f32,
    /// Current playback state.
    pub state: PlaybackState,
    /// Identifier of the currently active camera cut, if any.
    pub active_cut_id: Option<String>,
    /// Evaluated camera transform and lens state, if any cut is active or held.
    pub camera: Option<CameraShot>,
    /// Active subtitles ordered by start time.
    pub subtitles: Vec<ActiveSubtitle>,
    /// Evaluated screen fade overlay state.
    pub fade: FadeState,
    /// Events triggered during the most recent `advance` or `skip` call.
    pub triggered_events: Vec<TriggeredEvent>,
}

/// Runtime controller that advances and evaluates a [`CutsceneSequence`].
#[derive(Debug, Clone)]
pub struct CutsceneDirector {
    sequence: CutsceneSequence,
    state: PlaybackState,
    // Keep sub-frame increments between samples, even on long timelines.
    current_time: f64,
    playback_speed: f32,
    fired_once_ids: HashSet<String>,
    at_start_unfired: bool,
}

impl CutsceneDirector {
    /// Creates a new director in the [`PlaybackState::Stopped`] state at `t = 0.0`.
    #[must_use]
    pub fn new(mut sequence: CutsceneSequence) -> Self {
        sequence.sort_tracks();
        Self {
            sequence,
            state: PlaybackState::Stopped,
            current_time: 0.0,
            playback_speed: 1.0,
            fired_once_ids: HashSet::new(),
            at_start_unfired: true,
        }
    }

    /// Returns a reference to the underlying cutscene sequence.
    #[must_use]
    pub fn sequence(&self) -> &CutsceneSequence {
        &self.sequence
    }

    /// Returns a mutable reference to the underlying cutscene sequence.
    pub fn sequence_mut(&mut self) -> &mut CutsceneSequence {
        &mut self.sequence
    }

    /// Returns the current playback state.
    #[must_use]
    pub fn state(&self) -> PlaybackState {
        self.state
    }

    /// Returns the current playback timestamp in seconds.
    #[must_use]
    pub fn current_time(&self) -> f32 {
        self.current_time as f32
    }

    /// Returns the playback speed multiplier.
    #[must_use]
    pub fn playback_speed(&self) -> f32 {
        self.playback_speed
    }

    /// Sets the speed multiplier. Negative or non-finite speeds freeze the clock.
    pub fn set_playback_speed(&mut self, speed: f32) {
        self.playback_speed = if speed.is_finite() {
            speed.max(0.0)
        } else {
            0.0
        };
    }

    /// Returns `true` when the director is actively playing.
    #[must_use]
    pub fn is_playing(&self) -> bool {
        self.state == PlaybackState::Playing
    }

    /// Returns `true` when playback has finished or been skipped.
    #[must_use]
    pub fn is_finished(&self) -> bool {
        self.state == PlaybackState::Finished
    }

    /// Starts or resumes playback. If already finished, restarts from `0.0`.
    pub fn play(&mut self) {
        if self.state == PlaybackState::Finished {
            self.stop();
        }
        self.state = PlaybackState::Playing;
    }

    /// Pauses playback at the current timestamp.
    pub fn pause(&mut self) {
        if self.state == PlaybackState::Playing {
            self.state = PlaybackState::Paused;
        }
    }

    /// Stops playback, rewinds to `0.0`, and clears fired `fire_once` event history.
    pub fn stop(&mut self) {
        self.state = PlaybackState::Stopped;
        self.current_time = 0.0;
        self.fired_once_ids.clear();
        self.at_start_unfired = true;
    }

    /// Rewinds to `0.0`, clears fired event history, and begins playing immediately.
    pub fn restart(&mut self) {
        self.stop();
        self.state = PlaybackState::Playing;
    }

    /// Seeks to `time` (clamped to `[0.0, duration]`) without firing skipped events.
    ///
    /// Seeking backward clears `fire_once` tracking for events strictly after the target
    /// timestamp (and resets `at_start_unfired` when seeking to `0.0`) so scrubbing works cleanly.
    pub fn seek(&mut self, time: f32) -> CutsceneFrame {
        if time.is_nan() {
            return self.evaluate_at(self.current_time());
        }
        let clamped = time.clamp(0.0, self.sequence.duration.max(0.0));
        if f64::from(clamped) < self.current_time {
            self.fired_once_ids.retain(|id| {
                self.sequence
                    .events
                    .iter()
                    .find(|e| &e.id == id)
                    .is_some_and(|e| e.time <= clamped && clamped > 0.0)
            });
        }
        self.at_start_unfired = clamped == 0.0;
        self.current_time = f64::from(clamped);
        if self.state == PlaybackState::Finished && clamped < self.sequence.duration {
            self.state = PlaybackState::Paused;
        }
        self.evaluate_at(clamped)
    }

    /// Skips to the end of the sequence, triggers any remaining events up to `duration`,
    /// marks the director as [`PlaybackState::Finished`], and returns the final frame.
    /// For an unskippable sequence, returns the current frame without firing events.
    pub fn skip(&mut self) -> CutsceneFrame {
        if !self.sequence.skippable {
            return self.evaluate_at(self.current_time());
        }
        let end = self.sequence.duration.max(0.0);
        let triggered =
            self.collect_events(self.current_time, f64::from(end), self.at_start_unfired);
        self.at_start_unfired = false;
        self.current_time = f64::from(end);
        self.state = PlaybackState::Finished;

        let mut frame = self.evaluate_at(end);
        frame.triggered_events = triggered;
        frame
    }

    /// Advances playback by `delta_seconds * playback_speed` and returns the evaluated frame
    /// including any events crossed during this step.
    pub fn advance(&mut self, delta_seconds: f32) -> CutsceneFrame {
        if self.state != PlaybackState::Playing || !delta_seconds.is_finite() {
            return self.evaluate_at(self.current_time());
        }

        let dt = f64::from(delta_seconds.max(0.0)) * f64::from(self.playback_speed);
        let duration = f64::from(self.sequence.duration.max(0.0));
        let next = self.current_time + dt;
        let end = next.min(duration);
        let mut triggered = self.collect_events(self.current_time, end, self.at_start_unfired);
        self.at_start_unfired = false;
        self.current_time = end;

        if next >= duration {
            if !self.sequence.looping {
                self.state = PlaybackState::Finished;
            } else if duration > 0.0 {
                // The first interval ends at the outgoing loop's final marker.
                // Each subsequent interval includes the incoming loop's zero marker.
                let wraps = (next / duration).floor() as usize;
                for _ in 1..wraps {
                    let lap = self.collect_events(0.0, duration, true);
                    if lap.is_empty() {
                        break;
                    }
                    triggered.extend(lap);
                }
                self.current_time = next % duration;
                triggered.extend(self.collect_events(0.0, self.current_time, true));
            }
        }

        let mut frame = self.evaluate_at(self.current_time());
        frame.triggered_events = triggered;
        frame
    }

    /// Evaluates camera, subtitles, and fade tracks at `time` without mutating playback state
    /// or firing events.
    #[must_use]
    pub fn evaluate_at(&self, time: f32) -> CutsceneFrame {
        let duration = self.sequence.duration.max(0.0);
        let clamped_time = time.clamp(0.0, duration);
        let progress = if duration > 0.0 {
            (clamped_time / duration).clamp(0.0, 1.0)
        } else {
            0.0
        };

        let (active_cut_id, camera) = self.evaluate_camera(clamped_time);
        let subtitles = self.evaluate_subtitles(clamped_time);
        let fade = self.sequence.fade_track.evaluate(clamped_time);

        CutsceneFrame {
            time: clamped_time,
            duration,
            progress,
            state: self.state,
            active_cut_id,
            camera,
            subtitles,
            fade,
            triggered_events: Vec::new(),
        }
    }

    fn evaluate_camera(&self, time: f32) -> (Option<String>, Option<CameraShot>) {
        // Find the latest cut whose start_time <= time.
        let mut active_idx: Option<usize> = None;
        for (i, cut) in self.sequence.camera_cuts.iter().enumerate() {
            if cut.start_time <= time {
                active_idx = Some(i);
            } else {
                break;
            }
        }

        let Some(idx) = active_idx else {
            return (None, None);
        };

        let cut = &self.sequence.camera_cuts[idx];
        let current_shot = cut.sample_shot(time);

        let blended_shot = if idx > 0
            && cut.blend_in_duration > 0.0
            && (time - cut.start_time) < cut.blend_in_duration
        {
            let prev_cut = &self.sequence.camera_cuts[idx - 1];
            let prev_shot = prev_cut.sample_shot(time.min(prev_cut.end_time()));
            let raw_t = ((time - cut.start_time) / cut.blend_in_duration).clamp(0.0, 1.0);
            let eased_t = cut.blend_in_easing.sample(raw_t);
            prev_shot.lerp(&current_shot, eased_t)
        } else {
            current_shot
        };

        (Some(cut.id.clone()), Some(blended_shot))
    }

    fn evaluate_subtitles(&self, time: f32) -> Vec<ActiveSubtitle> {
        self.sequence
            .subtitles
            .iter()
            .filter(|cue| cue.is_active_at(time))
            .map(|cue| {
                let elapsed = (time - cue.start_time).max(0.0);
                let progress = if cue.duration > 0.0 {
                    (elapsed / cue.duration).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                ActiveSubtitle {
                    id: cue.id.clone(),
                    speaker: cue.speaker.clone(),
                    text: cue.text.clone(),
                    localization_key: cue.localization_key.clone(),
                    opacity: cue.opacity_at(time),
                    elapsed,
                    duration: cue.duration,
                    progress,
                }
            })
            .collect()
    }

    fn collect_events(
        &mut self,
        start_time: f64,
        end_time: f64,
        include_start: bool,
    ) -> Vec<TriggeredEvent> {
        let mut fired = Vec::new();
        for event in &self.sequence.events {
            let time = f64::from(event.time);
            let in_range =
                (time > start_time || (include_start && time == start_time)) && time <= end_time;
            if !in_range {
                continue;
            }
            if event.fire_once {
                if self.fired_once_ids.contains(&event.id) {
                    continue;
                }
                self.fired_once_ids.insert(event.id.clone());
            }
            fired.push(TriggeredEvent::from(event));
        }
        fired
    }
}

#[inline]
fn lerp_f32(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn approx_eq(a: f32, b: f32, eps: f32) -> bool {
        (a - b).abs() <= eps
    }

    #[test]
    fn easing_curves_endpoints_and_monotonicity() {
        let curves = [
            CutsceneEasing::Linear,
            CutsceneEasing::EaseIn,
            CutsceneEasing::EaseOut,
            CutsceneEasing::EaseInOut,
            CutsceneEasing::SmoothStep,
        ];
        for curve in curves {
            assert!(approx_eq(curve.sample(-0.5), 0.0, 1e-5));
            assert!(approx_eq(curve.sample(0.0), 0.0, 1e-5));
            assert!(approx_eq(curve.sample(1.0), 1.0, 1e-5));
            assert!(approx_eq(curve.sample(1.5), 1.0, 1e-5));
        }
        assert!(approx_eq(CutsceneEasing::Hold.sample(0.0), 0.0, 1e-5));
        assert!(approx_eq(CutsceneEasing::Hold.sample(0.99), 0.0, 1e-5));
        assert!(approx_eq(CutsceneEasing::Hold.sample(1.0), 1.0, 1e-5));
    }

    #[test]
    fn camera_hard_cut_and_blend_in() {
        let mut seq = CutsceneSequence::new("intro", "Intro", 10.0);
        let shot_a = CameraShot {
            position: Vec3::new(0.0, 2.0, 10.0),
            fov_degrees: 60.0,
            ..CameraShot::default()
        };
        let shot_b = CameraShot {
            position: Vec3::new(10.0, 4.0, 0.0),
            fov_degrees: 40.0,
            ..CameraShot::default()
        };

        seq.add_camera_cut(CameraCut::hard_cut("cut_a", 1.0, 4.0, shot_a.clone()));
        seq.add_camera_cut(
            CameraCut::hard_cut("cut_b", 5.0, 4.0, shot_b.clone())
                .with_blend_in(2.0, CutsceneEasing::Linear),
        );

        let director = CutsceneDirector::new(seq);

        // Before first cut.
        let before = director.evaluate_at(0.5);
        assert!(before.camera.is_none());
        assert!(before.active_cut_id.is_none());

        // Inside first cut.
        let mid_a = director.evaluate_at(3.0);
        assert_eq!(mid_a.active_cut_id.as_deref(), Some("cut_a"));
        assert_eq!(
            mid_a.camera.expect("camera expected").position,
            shot_a.position
        );

        // Halfway through 2s linear blend into cut_b.
        let mid_blend = director.evaluate_at(6.0);
        assert_eq!(mid_blend.active_cut_id.as_deref(), Some("cut_b"));
        let cam = mid_blend.camera.expect("camera expected");
        assert!(approx_eq(cam.position.x, 5.0, 1e-4));
        assert!(approx_eq(cam.position.y, 3.0, 1e-4));
        assert!(approx_eq(cam.position.z, 5.0, 1e-4));
        assert!(approx_eq(cam.fov_degrees, 50.0, 1e-4));

        // After blend completes.
        let after_blend = director.evaluate_at(8.0);
        assert_eq!(
            after_blend.camera.expect("camera expected").position,
            shot_b.position
        );
    }

    #[test]
    fn camera_internal_move_and_look_at() {
        let start = CameraShot::look_at(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, Vec3::Y, 50.0);
        let end = CameraShot::look_at(Vec3::new(0.0, 0.0, 1.0), Vec3::ZERO, Vec3::Y, 30.0);
        let cut = CameraCut::hard_cut("dolly", 0.0, 4.0, start)
            .with_camera_move(end, CutsceneEasing::Linear);

        let mid = cut.sample_shot(2.0);
        assert!(approx_eq(mid.position.z, 3.0, 1e-4));
        assert!(approx_eq(mid.fov_degrees, 40.0, 1e-4));

        // Looking straight along -Z should produce a forward vector near (0, 0, -1).
        let fwd = mid.rotation * Vec3::NEG_Z;
        assert!(approx_eq(fwd.z, -1.0, 1e-4));
    }

    #[test]
    fn subtitles_fade_and_overlap() {
        let mut seq = CutsceneSequence::new("dlg", "Dialogue", 10.0);
        seq.add_subtitle(
            SubtitleCue::new("s1", "First line", 1.0, 4.0)
                .with_speaker("Ava")
                .with_localization_key("cutscene.dlg.1")
                .with_fades(1.0, 1.0),
        );
        seq.add_subtitle(SubtitleCue::new("s2", "Overlay", 3.0, 2.0));

        let director = CutsceneDirector::new(seq);

        assert!(director.evaluate_at(0.9).subtitles.is_empty());

        let f_in = director.evaluate_at(1.5);
        assert_eq!(f_in.subtitles.len(), 1);
        assert_eq!(f_in.subtitles[0].speaker.as_deref(), Some("Ava"));
        assert!(approx_eq(f_in.subtitles[0].opacity, 0.5, 1e-4));

        let f_overlap = director.evaluate_at(3.5);
        assert_eq!(f_overlap.subtitles.len(), 2);
        assert!(approx_eq(f_overlap.subtitles[0].opacity, 1.0, 1e-4));
        assert!(approx_eq(f_overlap.subtitles[1].opacity, 1.0, 1e-4));

        let f_out = director.evaluate_at(4.5);
        assert_eq!(f_out.subtitles.len(), 2);
        assert!(approx_eq(f_out.subtitles[0].opacity, 0.5, 1e-4));

        assert!(director.evaluate_at(5.0).subtitles.is_empty());
    }

    #[test]
    fn fade_track_evaluation() {
        let mut track = FadeTrack::default();
        assert!(approx_eq(track.evaluate(1.0).alpha, 0.0, 1e-5));

        track.add_keyframe(FadeKeyframe::black(2.0, 0.0, CutsceneEasing::Linear));
        track.add_keyframe(FadeKeyframe::black(0.0, 1.0, CutsceneEasing::Linear));
        track.add_keyframe(FadeKeyframe::new(
            4.0,
            1.0,
            [1.0, 1.0, 1.0],
            CutsceneEasing::Linear,
        ));

        let f0 = track.evaluate(0.0);
        assert!(approx_eq(f0.alpha, 1.0, 1e-5));
        assert!(approx_eq(f0.color[0], 0.0, 1e-5));

        let f1 = track.evaluate(1.0);
        assert!(approx_eq(f1.alpha, 0.5, 1e-5));

        let f3 = track.evaluate(3.0);
        assert!(approx_eq(f3.alpha, 0.5, 1e-5));
        assert!(approx_eq(f3.color[0], 0.5, 1e-5));
        assert!(approx_eq(f3.color[1], 0.5, 1e-5));
        assert!(approx_eq(f3.color[2], 0.5, 1e-5));

        let f_end = track.evaluate(10.0);
        assert!(approx_eq(f_end.alpha, 1.0, 1e-5));
        assert!(approx_eq(f_end.color[0], 1.0, 1e-5));
    }

    #[test]
    fn events_playback_loop_and_fire_once() {
        let mut seq = CutsceneSequence::new("ev", "Events", 4.0);
        seq.looping = true;
        seq.add_event(
            CutsceneEvent::new("e_start", 0.0, "fade_music")
                .with_fire_once(true)
                .with_payload(json!({ "volume": 0.2 })),
        );
        seq.add_event(CutsceneEvent::new("e_mid", 2.0, "spawn_fx"));

        let mut director = CutsceneDirector::new(seq);
        director.play();

        let f1 = director.advance(1.0);
        assert_eq!(f1.triggered_events.len(), 1);
        assert_eq!(f1.triggered_events[0].id, "e_start");
        assert_eq!(f1.triggered_events[0].payload, json!({ "volume": 0.2 }));

        // Advance past midpoint.
        let f2 = director.advance(2.0);
        assert_eq!(f2.triggered_events.len(), 1);
        assert_eq!(f2.triggered_events[0].id, "e_mid");

        // Advance past loop boundary (3.0 -> 5.5, wraps to 1.5).
        // e_start has fire_once=true so it must NOT fire again.
        let f3 = director.advance(2.5);
        assert!(approx_eq(f3.time, 1.5, 1e-4));
        assert!(f3.triggered_events.is_empty());

        // Cross midpoint on second loop; e_mid SHOULD fire again.
        let f4 = director.advance(1.0);
        assert_eq!(f4.triggered_events.len(), 1);
        assert_eq!(f4.triggered_events[0].id, "e_mid");
    }

    #[test]
    fn multi_loop_step_matches_individual_steps_including_boundary_events() {
        let mut seq = CutsceneSequence::new("loop", "Loop", 2.0);
        seq.looping = true;
        seq.add_event(CutsceneEvent::new("start", 0.0, "start"));
        seq.add_event(CutsceneEvent::new("once", 0.5, "once").with_fire_once(true));
        seq.add_event(CutsceneEvent::new("a", 1.0, "a"));
        seq.add_event(CutsceneEvent::new("b", 1.0, "b"));
        seq.add_event(CutsceneEvent::new("end", 2.0, "end"));

        let mut director = CutsceneDirector::new(seq);
        director.seek(1.5);
        director.play();
        let mut stepped = director.clone();
        let frame = director.advance(4.5);
        let ids: Vec<_> = frame
            .triggered_events
            .iter()
            .map(|e| e.id.as_str())
            .collect();
        assert_eq!(
            ids,
            [
                "end", "start", "once", "a", "b", "end", "start", "a", "b", "end", "start"
            ]
        );
        assert_eq!(frame.time, 0.0);
        let events: Vec<_> = (0..9)
            .flat_map(|_| stepped.advance(0.5).triggered_events)
            .collect();
        assert_eq!(frame.triggered_events, events);
        assert!(director.advance(0.25).triggered_events.is_empty());
    }

    #[test]
    fn pause_preserves_the_frame_and_restart_rearms_the_sequence() {
        let mut seq = CutsceneSequence::new("intro", "Intro", 2.0);
        seq.skippable = false;
        seq.add_fade_keyframe(FadeKeyframe::black(0.0, 0.0, CutsceneEasing::Linear));
        seq.add_fade_keyframe(FadeKeyframe::black(2.0, 1.0, CutsceneEasing::Linear));
        seq.add_event(CutsceneEvent::new("start", 0.0, "start").with_fire_once(true));
        seq.add_event(CutsceneEvent::new("end", 2.0, "end").with_fire_once(true));

        let mut director = CutsceneDirector::new(seq);
        director.set_playback_speed(2.0);
        director.play();
        let first = director.advance(0.25);
        assert_eq!(first.time, 0.5);
        assert_eq!(first.fade.alpha, 0.25);
        assert_eq!(first.triggered_events.len(), 1);
        assert_eq!(first.triggered_events[0].id, "start");
        director.pause();
        let paused = director.advance(10.0);
        assert_eq!(paused.state, PlaybackState::Paused);
        assert_eq!(paused.time, first.time);
        assert_eq!(paused.fade, first.fade);
        assert!(paused.triggered_events.is_empty());
        assert_eq!(director.skip(), paused);
        director.play();
        let finished = director.advance(0.75);
        assert_eq!(finished.state, PlaybackState::Finished);
        assert_eq!(finished.triggered_events.len(), 1);
        assert_eq!(finished.triggered_events[0].id, "end");
        director.play();
        assert_eq!(director.advance(0.25), first);
        director.pause();
        director.restart();
        assert_eq!(director.advance(0.25), first);
    }

    #[test]
    fn fractional_steps_accumulate_on_a_long_timeline() {
        const MARKER_TIME: f32 = 1_000_000.0 + 0.125;
        let mut seq = CutsceneSequence::new("long", "Long", 1_000_001.0);
        seq.add_event(CutsceneEvent::new("marker", MARKER_TIME, "marker"));
        let mut director = CutsceneDirector::new(seq);
        director.seek(1_000_000.0);
        director.play();
        for _ in 0..7 {
            assert!(director.advance(1.0 / 64.0).triggered_events.is_empty());
        }
        let frame = director.advance(1.0 / 64.0);
        assert_eq!(frame.time, MARKER_TIME);
        assert_eq!(frame.triggered_events.len(), 1);
        assert_eq!(frame.triggered_events[0].id, "marker");
    }

    #[test]
    fn short_sequence_interpolates_and_seeking_onto_a_cue_is_silent() {
        let duration = f32::EPSILON;
        let mut seq = CutsceneSequence::new("short", "Short", duration);
        seq.add_event(CutsceneEvent::new("middle", duration * 0.5, "middle"));
        seq.add_fade_keyframe(FadeKeyframe::black(0.0, 0.0, CutsceneEasing::Linear));
        seq.add_fade_keyframe(FadeKeyframe::black(duration, 1.0, CutsceneEasing::Linear));
        let mut director = CutsceneDirector::new(seq);
        director.seek(duration * 0.5);
        director.play();
        let frame = director.advance(0.0);
        assert_eq!(frame.fade.alpha, 0.5);
        assert_eq!(frame.progress, 0.5);
        assert!(frame.triggered_events.is_empty());
        assert_eq!(
            director.advance(duration * 0.5).state,
            PlaybackState::Finished
        );
    }

    #[test]
    fn skip_seek_and_json_roundtrip() {
        let mut seq = CutsceneSequence::new("skip_test", "Skip Test", 5.0);
        seq.add_event(CutsceneEvent::new("e1", 1.0, "cue1"));
        seq.add_event(CutsceneEvent::new("e2", 4.0, "cue2").with_fire_once(true));
        seq.add_camera_cut(CameraCut::hard_cut("c1", 0.0, 5.0, CameraShot::default()));
        seq.add_subtitle(SubtitleCue::new("sub1", "Hello", 0.0, 3.0));
        seq.add_fade_keyframe(FadeKeyframe::black(0.0, 0.0, CutsceneEasing::Linear));

        let json = seq.to_json().expect("serialize cutscene");
        let parsed = CutsceneSequence::from_json(&json).expect("deserialize cutscene");
        assert_eq!(parsed, seq);

        let mut director = CutsceneDirector::new(parsed);
        director.play();
        let _ = director.advance(1.5);

        let skipped = director.skip();
        assert_eq!(skipped.state, PlaybackState::Finished);
        assert!(approx_eq(skipped.time, 5.0, 1e-5));
        assert_eq!(skipped.triggered_events.len(), 1);
        assert_eq!(skipped.triggered_events[0].id, "e2");

        // Seeking backward clears e2's fire_once flag and sets state to Paused.
        let rewound = director.seek(0.0);
        assert_eq!(rewound.state, PlaybackState::Paused);
        director.play();
        let replay = director.advance(4.5);
        assert_eq!(replay.triggered_events.len(), 2);
    }

    #[test]
    fn auto_duration_computes_max_track_end() {
        let mut seq = CutsceneSequence::new("auto", "Auto", 1.0);
        seq.add_camera_cut(CameraCut::hard_cut("c1", 1.0, 5.5, CameraShot::default()));
        seq.add_subtitle(SubtitleCue::new("s1", "Line", 2.0, 2.0));
        seq.add_fade_keyframe(FadeKeyframe::black(8.0, 1.0, CutsceneEasing::Linear));
        seq.add_event(CutsceneEvent::new("e1", 3.0, "ping"));
        // Bulk edits and deserialization can leave the public tracks unordered.
        seq.fade_track
            .keyframes
            .push(FadeKeyframe::black(0.0, 0.0, CutsceneEasing::Linear));
        assert!(approx_eq(seq.auto_duration(), 8.0, 1e-5));
        seq.events
            .insert(0, CutsceneEvent::new("late", 9.0, "late"));
        assert!(approx_eq(seq.auto_duration(), 9.0, 1e-5));
    }
}
