//! Input and state-delta replay recorder/player with frame stepping, seeking, and serde roundtrip.

use glam::{Quat, Vec2, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

/// Current binary/JSON schema version for serialized replays.
pub const REPLAY_FORMAT_VERSION: u32 = 1;

/// Recorded user or simulation input event captured during a frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum InputEvent {
    /// A key or logical button transitioned to the pressed state.
    KeyDown { key: String },
    /// A key or logical button transitioned to the released state.
    KeyUp { key: String },
    /// Pointer moved to `position` with per-event relative `delta`.
    PointerMove { position: Vec2, delta: Vec2 },
    /// Pointer/mouse button state changed.
    PointerButton { button: u8, pressed: bool },
    /// Scroll wheel delta event.
    Scroll { delta: Vec2 },
    /// Analog axis value (e.g. gamepad stick or trigger).
    Axis { name: String, value: f32 },
    /// Extensible game-specific input payload.
    Custom {
        kind: String,
        payload: serde_json::Value,
    },
}

/// Partial transform update applied to an entity.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TransformDelta {
    /// New world/local position, if changed.
    pub position: Option<Vec3>,
    /// New world/local rotation, if changed.
    pub rotation: Option<Quat>,
    /// New world/local scale, if changed.
    pub scale: Option<Vec3>,
}

impl TransformDelta {
    /// Returns `true` when no transform component is set.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.position.is_none() && self.rotation.is_none() && self.scale.is_none()
    }
}

/// Incremental simulation state mutation recorded during a frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum StateDelta {
    /// Updates one or more transform components on `entity`.
    SetTransform { entity: u64, delta: TransformDelta },
    /// Sets a named property on `entity`.
    SetProperty {
        entity: u64,
        key: String,
        value: serde_json::Value,
    },
    /// Removes a named property from `entity`.
    RemoveProperty { entity: u64, key: String },
    /// Spawns a new entity with the given identifier and tag.
    SpawnEntity { entity: u64, tag: String },
    /// Despawns an existing entity.
    DespawnEntity { entity: u64 },
    /// Extensible game-specific state delta payload.
    Custom {
        kind: String,
        payload: serde_json::Value,
    },
}

/// A single recorded replay frame containing its inputs, deltas, and optional keyframe snapshot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReplayFrame {
    /// Monotonic frame number assigned by the recorder.
    pub index: u64,
    /// Cumulative elapsed simulation time at the end of this frame, in seconds.
    pub time_secs: f64,
    /// Delta time covered by this frame, in seconds.
    pub dt_secs: f32,
    /// Inputs recorded during this frame.
    pub inputs: Vec<InputEvent>,
    /// State deltas committed during this frame.
    pub deltas: Vec<StateDelta>,
    /// Marks this frame as a seek keyframe.
    pub is_keyframe: bool,
    /// Optional full state snapshot attached to this frame for fast seeking.
    pub snapshot: Option<serde_json::Value>,
}

impl ReplayFrame {
    /// Creates an empty replay frame at `index`, `time_secs`, and `dt_secs`.
    #[must_use]
    pub fn new(index: u64, time_secs: f64, dt_secs: f32) -> Self {
        Self {
            index,
            time_secs,
            dt_secs,
            inputs: Vec::new(),
            deltas: Vec::new(),
            is_keyframe: false,
            snapshot: None,
        }
    }

    /// Returns `true` when the frame has no inputs, no deltas, and no snapshot.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.inputs.is_empty() && self.deltas.is_empty() && self.snapshot.is_none()
    }
}

/// Metadata header stored alongside a replay recording.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReplayHeader {
    /// Schema version (matches [`REPLAY_FORMAT_VERSION`]).
    pub format_version: u32,
    /// Human-readable replay title.
    pub title: String,
    /// Nominal fixed timestep used during recording, in seconds.
    pub fixed_dt_secs: f32,
    /// Automatic keyframe cadence in frames (`0` means manual keyframes only).
    pub keyframe_interval: u64,
    /// Deterministic key-value metadata map.
    pub metadata: BTreeMap<String, String>,
}

impl Default for ReplayHeader {
    fn default() -> Self {
        Self {
            format_version: REPLAY_FORMAT_VERSION,
            title: String::new(),
            fixed_dt_secs: 1.0 / 60.0,
            keyframe_interval: 60,
            metadata: BTreeMap::new(),
        }
    }
}

impl ReplayHeader {
    /// Creates a replay header with the given title and nominal fixed timestep.
    #[must_use]
    pub fn new(title: impl Into<String>, fixed_dt_secs: f32) -> Self {
        Self {
            title: title.into(),
            fixed_dt_secs,
            ..Self::default()
        }
    }
}

/// Errors produced by replay recording, validation, serialization, or seeking.
#[derive(Debug, Clone, PartialEq)]
pub enum ReplayError {
    /// Serialized replay uses an unsupported [`ReplayHeader::format_version`].
    UnsupportedVersion { found: u32, expected: u32 },
    /// Frame indices were not strictly increasing.
    NonMonotonicFrameIndex { prev: u64, found: u64, at: usize },
    /// Frame timestamps decreased between consecutive frames.
    NonMonotonicTime { prev: f64, found: f64, at: usize },
    /// A frame or commit call provided a negative or non-finite delta time.
    InvalidDeltaTime { dt: f32, at: Option<usize> },
    /// Requested seek frame index is out of bounds.
    InvalidSeekFrame {
        requested: usize,
        frame_count: usize,
    },
    /// Operation requires at least one recorded frame.
    EmptyReplay,
    /// Tried to commit frames while the recorder is not active.
    NotRecording,
    /// JSON serialization or deserialization failed.
    Serialization(String),
}

impl fmt::Display for ReplayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedVersion { found, expected } => {
                write!(
                    f,
                    "unsupported replay format version {found} (expected {expected})"
                )
            }
            Self::NonMonotonicFrameIndex { prev, found, at } => {
                write!(
                    f,
                    "non-monotonic frame index at {at}: {found} is not greater than {prev}"
                )
            }
            Self::NonMonotonicTime { prev, found, at } => {
                write!(
                    f,
                    "non-monotonic frame timestamp at {at}: {found}s < {prev}s"
                )
            }
            Self::InvalidDeltaTime { dt, at: Some(at) } => {
                write!(f, "invalid delta time {dt}s at frame {at}")
            }
            Self::InvalidDeltaTime { dt, at: None } => {
                write!(f, "invalid delta time {dt}s")
            }
            Self::InvalidSeekFrame {
                requested,
                frame_count,
            } => {
                write!(
                    f,
                    "cannot seek to frame {requested} (replay has {frame_count} frames)"
                )
            }
            Self::EmptyReplay => write!(f, "replay contains no frames"),
            Self::NotRecording => write!(f, "replay recorder is not currently recording"),
            Self::Serialization(msg) => write!(f, "replay serialization error: {msg}"),
        }
    }
}

impl std::error::Error for ReplayError {}

impl From<serde_json::Error> for ReplayError {
    fn from(err: serde_json::Error) -> Self {
        Self::Serialization(err.to_string())
    }
}

/// Complete serializable replay asset containing header, initial snapshot, and frame stream.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReplayData {
    /// Replay header and metadata.
    pub header: ReplayHeader,
    /// Optional baseline snapshot captured before frame 0.
    pub initial_snapshot: Option<serde_json::Value>,
    /// Ordered sequence of recorded frames.
    pub frames: Vec<ReplayFrame>,
}

impl ReplayData {
    /// Creates an empty replay with `header`.
    #[must_use]
    pub fn new(header: ReplayHeader) -> Self {
        Self {
            header,
            initial_snapshot: None,
            frames: Vec::new(),
        }
    }

    /// Number of recorded frames.
    #[must_use]
    pub fn frame_count(&self) -> usize {
        self.frames.len()
    }

    /// Returns `true` if no frames have been recorded.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    /// Total duration of the replay in seconds (`0.0` if empty).
    #[must_use]
    pub fn duration_secs(&self) -> f64 {
        self.frames.last().map_or(0.0, |f| f.time_secs)
    }

    /// Returns the frame at slice index `index`.
    #[must_use]
    pub fn frame(&self, index: usize) -> Option<&ReplayFrame> {
        self.frames.get(index)
    }

    /// Finds a frame by its recorded monotonic [`ReplayFrame::index`] using binary search.
    #[must_use]
    pub fn frame_by_number(&self, frame_index: u64) -> Option<&ReplayFrame> {
        self.frames
            .binary_search_by_key(&frame_index, |f| f.index)
            .ok()
            .and_then(|idx| self.frames.get(idx))
    }

    /// Returns the index of the latest keyframe at or before `target_index`.
    #[must_use]
    pub fn nearest_keyframe_index(&self, target_index: usize) -> Option<usize> {
        if self.frames.is_empty() {
            return None;
        }
        let upper = target_index.min(self.frames.len() - 1);
        self.frames[..=upper].iter().rposition(|f| f.is_keyframe)
    }

    /// Returns the index of the latest snapshot-bearing keyframe at or before `target_index`.
    #[must_use]
    pub fn nearest_snapshot_index(&self, target_index: usize) -> Option<usize> {
        if self.frames.is_empty() {
            return None;
        }
        let upper = target_index.min(self.frames.len() - 1);
        self.frames[..=upper]
            .iter()
            .rposition(|f| f.is_keyframe && f.snapshot.is_some())
    }

    /// Returns the frame index corresponding to `time_secs` (clamped to valid range).
    #[must_use]
    pub fn frame_index_for_time(&self, time_secs: f64) -> Option<usize> {
        if self.frames.is_empty() {
            return None;
        }
        let clamped = if time_secs.is_nan() {
            0.0
        } else {
            time_secs.clamp(0.0, self.duration_secs())
        };
        let pos = self.frames.partition_point(|f| f.time_secs <= clamped);
        Some(pos.saturating_sub(1))
    }

    /// Validates schema version, frame ordering, timestamps, and delta times.
    pub fn validate(&self) -> Result<(), ReplayError> {
        if self.header.format_version != REPLAY_FORMAT_VERSION {
            return Err(ReplayError::UnsupportedVersion {
                found: self.header.format_version,
                expected: REPLAY_FORMAT_VERSION,
            });
        }
        let mut prev_index: Option<u64> = None;
        let mut prev_time: Option<f64> = None;
        for (i, frame) in self.frames.iter().enumerate() {
            if !frame.dt_secs.is_finite() || frame.dt_secs < 0.0 {
                return Err(ReplayError::InvalidDeltaTime {
                    dt: frame.dt_secs,
                    at: Some(i),
                });
            }
            if !frame.time_secs.is_finite() {
                return Err(ReplayError::NonMonotonicTime {
                    prev: prev_time.unwrap_or(0.0),
                    found: frame.time_secs,
                    at: i,
                });
            }
            if let Some(prev) = prev_index
                && frame.index <= prev
            {
                return Err(ReplayError::NonMonotonicFrameIndex {
                    prev,
                    found: frame.index,
                    at: i,
                });
            }
            if let Some(prev) = prev_time
                && frame.time_secs < prev
            {
                return Err(ReplayError::NonMonotonicTime {
                    prev,
                    found: frame.time_secs,
                    at: i,
                });
            }
            prev_index = Some(frame.index);
            prev_time = Some(frame.time_secs);
        }
        Ok(())
    }

    /// Serializes this replay to compact JSON.
    pub fn to_json(&self) -> Result<String, ReplayError> {
        Ok(serde_json::to_string(self)?)
    }

    /// Serializes this replay to pretty-printed JSON.
    pub fn to_json_pretty(&self) -> Result<String, ReplayError> {
        Ok(serde_json::to_string_pretty(self)?)
    }

    /// Deserializes a replay from JSON and validates its contents.
    pub fn from_json(json: &str) -> Result<Self, ReplayError> {
        let data: Self = serde_json::from_str(json)?;
        data.validate()?;
        Ok(data)
    }

    /// Serializes this replay to UTF-8 JSON bytes.
    pub fn to_json_bytes(&self) -> Result<Vec<u8>, ReplayError> {
        Ok(serde_json::to_vec(self)?)
    }

    /// Deserializes a replay from UTF-8 JSON bytes and validates its contents.
    pub fn from_json_bytes(bytes: &[u8]) -> Result<Self, ReplayError> {
        let data: Self = serde_json::from_slice(bytes)?;
        data.validate()?;
        Ok(data)
    }
}

/// Reconstruction instructions produced when seeking a [`ReplayPlayer`].
///
/// Callers restore `snapshot` (if present) and then apply every delta yielded by
/// [`SeekPlan::iter_deltas`] in order to reach `target_index`.
#[derive(Debug, Clone, PartialEq)]
pub struct SeekPlan<'a> {
    /// Destination frame slice index.
    pub target_index: usize,
    /// Slice index of the snapshot-bearing keyframe chosen as the restore point, if any.
    pub snapshot_frame: Option<usize>,
    /// Baseline snapshot to load before replaying deltas (`initial_snapshot` when `snapshot_frame` is `None`).
    pub snapshot: Option<&'a serde_json::Value>,
    /// Slice index of the first frame whose deltas must be re-applied.
    pub replay_from_index: usize,
    /// Contiguous slice of frames whose deltas must be re-applied to reach `target_index`.
    pub frames_to_replay: &'a [ReplayFrame],
}

impl<'a> SeekPlan<'a> {
    /// Iterates over every [`StateDelta`] across [`Self::frames_to_replay`] in chronological order.
    pub fn iter_deltas(&self) -> impl Iterator<Item = &'a StateDelta> {
        self.frames_to_replay.iter().flat_map(|f| f.deltas.iter())
    }

    /// Iterates over every [`InputEvent`] across [`Self::frames_to_replay`] in chronological order.
    pub fn iter_inputs(&self) -> impl Iterator<Item = &'a InputEvent> {
        self.frames_to_replay.iter().flat_map(|f| f.inputs.iter())
    }
}

/// Captures per-frame input events and state deltas into a [`ReplayData`] recording.
#[derive(Debug, Clone)]
pub struct ReplayRecorder {
    data: ReplayData,
    recording: bool,
    next_frame_index: u64,
    elapsed_secs: f64,
    pending_inputs: Vec<InputEvent>,
    pending_deltas: Vec<StateDelta>,
}

impl ReplayRecorder {
    /// Creates a new idle recorder configured with `header`.
    #[must_use]
    pub fn new(header: ReplayHeader) -> Self {
        Self {
            data: ReplayData::new(header),
            recording: false,
            next_frame_index: 0,
            elapsed_secs: 0.0,
            pending_inputs: Vec::new(),
            pending_deltas: Vec::new(),
        }
    }

    /// Begins a new recording session, clearing any previously buffered frames.
    pub fn start(&mut self, initial_snapshot: Option<serde_json::Value>) {
        self.data.initial_snapshot = initial_snapshot;
        self.data.frames.clear();
        self.pending_inputs.clear();
        self.pending_deltas.clear();
        self.next_frame_index = 0;
        self.elapsed_secs = 0.0;
        self.recording = true;
    }

    /// Begins a new recording session by serializing `initial_state` to a JSON snapshot.
    pub fn start_with_state<T: Serialize>(&mut self, initial_state: &T) -> Result<(), ReplayError> {
        let snapshot = serde_json::to_value(initial_state)?;
        self.start(Some(snapshot));
        Ok(())
    }

    /// Returns `true` if the recorder is actively capturing frames.
    #[must_use]
    pub fn is_recording(&self) -> bool {
        self.recording
    }

    /// Number of committed frames in the current recording.
    #[must_use]
    pub fn frame_count(&self) -> usize {
        self.data.frames.len()
    }

    /// Total elapsed simulation time committed so far, in seconds.
    #[must_use]
    pub fn elapsed_secs(&self) -> f64 {
        self.elapsed_secs
    }

    /// Number of input events queued for the next frame commit.
    #[must_use]
    pub fn pending_input_count(&self) -> usize {
        self.pending_inputs.len()
    }

    /// Number of state deltas queued for the next frame commit.
    #[must_use]
    pub fn pending_delta_count(&self) -> usize {
        self.pending_deltas.len()
    }

    /// Borrows the accumulated replay data.
    #[must_use]
    pub fn data(&self) -> &ReplayData {
        &self.data
    }

    /// Returns `true` when the next frame to be committed aligns with `keyframe_interval`.
    #[must_use]
    pub fn should_emit_keyframe(&self) -> bool {
        let interval = self.data.header.keyframe_interval;
        interval > 0 && self.next_frame_index.is_multiple_of(interval)
    }

    /// Queues an input event for the next committed frame. Ignored when not recording.
    pub fn record_input(&mut self, event: InputEvent) {
        if self.recording {
            self.pending_inputs.push(event);
        }
    }

    /// Queues a state delta for the next committed frame. Ignored when not recording.
    pub fn record_delta(&mut self, delta: StateDelta) {
        if self.recording {
            self.pending_deltas.push(delta);
        }
    }

    /// Commits all pending inputs and deltas into the next frame.
    pub fn commit_frame(&mut self, dt_secs: f32) -> Result<&ReplayFrame, ReplayError> {
        self.commit_frame_with_snapshot(dt_secs, None)
    }

    /// Commits all pending inputs and deltas into the next frame with an optional snapshot.
    ///
    /// Providing `Some(snapshot)` always marks the committed frame as a keyframe.
    pub fn commit_frame_with_snapshot(
        &mut self,
        dt_secs: f32,
        snapshot: Option<serde_json::Value>,
    ) -> Result<&ReplayFrame, ReplayError> {
        if !self.recording {
            return Err(ReplayError::NotRecording);
        }
        if !dt_secs.is_finite() || dt_secs < 0.0 {
            return Err(ReplayError::InvalidDeltaTime {
                dt: dt_secs,
                at: None,
            });
        }

        let is_keyframe = snapshot.is_some() || self.should_emit_keyframe();
        let index = self.next_frame_index;
        self.next_frame_index = self.next_frame_index.saturating_add(1);
        self.elapsed_secs += f64::from(dt_secs);

        let frame = ReplayFrame {
            index,
            time_secs: self.elapsed_secs,
            dt_secs,
            inputs: std::mem::take(&mut self.pending_inputs),
            deltas: std::mem::take(&mut self.pending_deltas),
            is_keyframe,
            snapshot,
        };
        self.data.frames.push(frame);
        Ok(self.data.frames.last().expect("frame was just pushed"))
    }

    /// Stops recording and returns a reference to the completed [`ReplayData`].
    pub fn stop(&mut self) -> &ReplayData {
        self.recording = false;
        self.pending_inputs.clear();
        self.pending_deltas.clear();
        &self.data
    }

    /// Consumes the recorder and returns its accumulated [`ReplayData`].
    #[must_use]
    pub fn finish(mut self) -> ReplayData {
        self.recording = false;
        self.data
    }
}

/// Playback transport state of a [`ReplayPlayer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PlaybackState {
    #[default]
    Stopped,
    Playing,
    Paused,
}

/// Deterministic playback controller supporting frame stepping, time advancement, and seeking.
#[derive(Debug, Clone)]
pub struct ReplayPlayer {
    data: ReplayData,
    cursor: usize,
    playback_state: PlaybackState,
    playback_speed: f32,
    looping: bool,
    playhead_secs: f64,
}

impl ReplayPlayer {
    /// Creates a new stopped player positioned at frame `0`.
    #[must_use]
    pub fn new(data: ReplayData) -> Self {
        Self {
            data,
            cursor: 0,
            playback_state: PlaybackState::Stopped,
            playback_speed: 1.0,
            looping: false,
            playhead_secs: 0.0,
        }
    }

    /// Deserializes and validates a replay from JSON into a new player.
    pub fn from_json(json: &str) -> Result<Self, ReplayError> {
        Ok(Self::new(ReplayData::from_json(json)?))
    }

    /// Borrows the underlying replay asset.
    #[must_use]
    pub fn data(&self) -> &ReplayData {
        &self.data
    }

    /// Current frame slice index.
    #[must_use]
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// Current transport state.
    #[must_use]
    pub fn state(&self) -> PlaybackState {
        self.playback_state
    }

    /// Playback speed multiplier (`1.0` is real-time).
    #[must_use]
    pub fn speed(&self) -> f32 {
        self.playback_speed
    }

    /// Returns `true` if playback wraps to frame 0 after the final frame.
    #[must_use]
    pub fn is_looping(&self) -> bool {
        self.looping
    }

    /// Current playhead timestamp in seconds.
    #[must_use]
    pub fn playhead_secs(&self) -> f64 {
        self.playhead_secs
    }

    /// Total number of frames in the loaded replay.
    #[must_use]
    pub fn frame_count(&self) -> usize {
        self.data.frames.len()
    }

    /// Total duration of the loaded replay in seconds.
    #[must_use]
    pub fn duration_secs(&self) -> f64 {
        self.data.duration_secs()
    }

    /// Returns `true` when the replay is empty or positioned on the final frame (non-looping).
    #[must_use]
    pub fn is_finished(&self) -> bool {
        if self.data.frames.is_empty() {
            return true;
        }
        !self.looping && self.cursor + 1 >= self.data.frames.len()
    }

    /// Returns the frame currently under the cursor, if any.
    #[must_use]
    pub fn current_frame(&self) -> Option<&ReplayFrame> {
        self.data.frames.get(self.cursor)
    }

    /// Starts or resumes playback.
    pub fn play(&mut self) {
        if !self.data.frames.is_empty() {
            self.playback_state = PlaybackState::Playing;
        }
    }

    /// Pauses playback at the current cursor.
    pub fn pause(&mut self) {
        if self.playback_state == PlaybackState::Playing {
            self.playback_state = PlaybackState::Paused;
        }
    }

    /// Stops playback and rewinds the cursor to frame `0`.
    pub fn stop(&mut self) {
        self.playback_state = PlaybackState::Stopped;
        self.cursor = 0;
        self.playhead_secs = 0.0;
    }

    /// Sets the playback speed multiplier. Negative or non-finite values are clamped to `0.0`.
    pub fn set_speed(&mut self, speed: f32) {
        self.playback_speed = if speed.is_finite() && speed >= 0.0 {
            speed
        } else {
            0.0
        };
    }

    /// Enables or disables looping at the end of the replay.
    pub fn set_looping(&mut self, looping: bool) {
        self.looping = looping;
    }

    /// Steps forward by one frame, returning the newly selected frame.
    ///
    /// At the end of a non-looping replay, playback pauses on the last frame and returns `None`.
    pub fn step_forward(&mut self) -> Option<&ReplayFrame> {
        let len = self.data.frames.len();
        if len == 0 {
            return None;
        }
        if self.cursor + 1 < len {
            self.cursor += 1;
            self.playhead_secs = self.data.frames[self.cursor].time_secs;
            Some(&self.data.frames[self.cursor])
        } else if self.looping {
            self.cursor = 0;
            self.playhead_secs = self.data.frames[0].time_secs;
            Some(&self.data.frames[0])
        } else {
            self.playback_state = PlaybackState::Paused;
            None
        }
    }

    /// Steps backward by one frame, returning the newly selected frame.
    ///
    /// At frame `0` of a non-looping replay, stays at `0` and returns `None`.
    pub fn step_backward(&mut self) -> Option<&ReplayFrame> {
        let len = self.data.frames.len();
        if len == 0 {
            return None;
        }
        if self.cursor > 0 {
            self.cursor -= 1;
            self.playhead_secs = self.data.frames[self.cursor].time_secs;
            Some(&self.data.frames[self.cursor])
        } else if self.looping {
            self.cursor = len - 1;
            self.playhead_secs = self.data.frames[self.cursor].time_secs;
            Some(&self.data.frames[self.cursor])
        } else {
            None
        }
    }

    /// Advances playback time by `dt_secs * speed` while [`PlaybackState::Playing`].
    ///
    /// Returns every frame crossed during this tick in playback order.
    pub fn advance(&mut self, dt_secs: f32) -> Vec<&ReplayFrame> {
        if self.playback_state != PlaybackState::Playing
            || self.data.frames.is_empty()
            || !dt_secs.is_finite()
            || dt_secs <= 0.0
            || self.playback_speed <= 0.0
        {
            return Vec::new();
        }

        let duration = self.duration_secs();
        let mut target_time =
            self.playhead_secs + f64::from(dt_secs) * f64::from(self.playback_speed);
        let mut emitted = Vec::new();

        loop {
            while self.cursor + 1 < self.data.frames.len()
                && self.data.frames[self.cursor + 1].time_secs <= target_time
            {
                self.cursor += 1;
                emitted.push(&self.data.frames[self.cursor]);
            }

            if self.cursor + 1 >= self.data.frames.len() && target_time >= duration {
                if self.looping && duration > 0.0 {
                    target_time -= duration;
                    self.cursor = 0;
                    emitted.push(&self.data.frames[0]);
                    continue;
                }
                self.playhead_secs = duration;
                self.playback_state = PlaybackState::Paused;
            } else {
                self.playhead_secs = target_time;
            }
            break;
        }

        emitted
    }

    /// Seeks directly to frame slice index `target_index` and returns a [`SeekPlan`].
    pub fn seek_frame(&mut self, target_index: usize) -> Result<SeekPlan<'_>, ReplayError> {
        let len = self.data.frames.len();
        if len == 0 {
            return Err(ReplayError::EmptyReplay);
        }
        if target_index >= len {
            return Err(ReplayError::InvalidSeekFrame {
                requested: target_index,
                frame_count: len,
            });
        }

        self.cursor = target_index;
        self.playhead_secs = self.data.frames[target_index].time_secs;

        if let Some(kf_idx) = self.data.nearest_snapshot_index(target_index) {
            let replay_from_index = kf_idx + 1;
            let frames_to_replay = if replay_from_index <= target_index {
                &self.data.frames[replay_from_index..=target_index]
            } else {
                &[]
            };
            Ok(SeekPlan {
                target_index,
                snapshot_frame: Some(kf_idx),
                snapshot: self.data.frames[kf_idx].snapshot.as_ref(),
                replay_from_index,
                frames_to_replay,
            })
        } else {
            Ok(SeekPlan {
                target_index,
                snapshot_frame: None,
                snapshot: self.data.initial_snapshot.as_ref(),
                replay_from_index: 0,
                frames_to_replay: &self.data.frames[..=target_index],
            })
        }
    }

    /// Seeks to the latest frame at or before `time_secs` (clamped to `[0.0, duration]`).
    pub fn seek_time(&mut self, time_secs: f64) -> Result<SeekPlan<'_>, ReplayError> {
        let target_index = self
            .data
            .frame_index_for_time(time_secs)
            .ok_or(ReplayError::EmptyReplay)?;
        self.seek_frame(target_index)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn build_sample_replay() -> ReplayData {
        let mut header = ReplayHeader::new("sample-run", 0.1);
        header.keyframe_interval = 3;
        header.metadata.insert("map".into(), "arena_01".into());
        header.metadata.insert("seed".into(), "42".into());

        let mut rec = ReplayRecorder::new(header);
        rec.start(Some(json!({"hp": 100, "pos": [0, 0, 0]})));

        for i in 0..6u64 {
            rec.record_input(InputEvent::KeyDown {
                key: format!("K{i}"),
            });
            rec.record_delta(StateDelta::SetTransform {
                entity: 1,
                delta: TransformDelta {
                    position: Some(Vec3::new(i as f32, 0.0, 0.0)),
                    rotation: None,
                    scale: None,
                },
            });
            let snap = if i == 3 {
                Some(json!({"hp": 80, "pos": [3, 0, 0]}))
            } else {
                None
            };
            rec.commit_frame_with_snapshot(0.1, snap).unwrap();
        }
        rec.finish()
    }

    #[test]
    fn recorder_tracks_pending_keyframes_and_guards_errors() {
        let mut header = ReplayHeader::new("rec-test", 0.5);
        header.keyframe_interval = 2;
        let mut rec = ReplayRecorder::new(header);

        // Recording calls while idle are ignored; commits fail cleanly.
        rec.record_input(InputEvent::KeyDown { key: "W".into() });
        assert_eq!(rec.pending_input_count(), 0);
        assert_eq!(rec.commit_frame(0.5), Err(ReplayError::NotRecording));

        rec.start(None);
        assert!(rec.is_recording());
        assert!(rec.should_emit_keyframe()); // frame 0

        assert_eq!(
            rec.commit_frame(-0.1),
            Err(ReplayError::InvalidDeltaTime { dt: -0.1, at: None })
        );
        assert!(matches!(
            rec.commit_frame(f32::NAN),
            Err(ReplayError::InvalidDeltaTime { dt, at: None }) if dt.is_nan()
        ));

        rec.record_input(InputEvent::KeyDown { key: "W".into() });
        rec.record_delta(StateDelta::SpawnEntity {
            entity: 7,
            tag: "player".into(),
        });
        assert_eq!(rec.pending_input_count(), 1);
        assert_eq!(rec.pending_delta_count(), 1);

        let f0 = rec.commit_frame(0.5).unwrap();
        assert_eq!(f0.index, 0);
        assert!(f0.is_keyframe);
        assert_eq!(rec.pending_input_count(), 0);
        assert_eq!(rec.pending_delta_count(), 0);

        let f1 = rec.commit_frame(0.5).unwrap();
        assert_eq!(f1.index, 1);
        assert!(!f1.is_keyframe);

        let f2 = rec
            .commit_frame_with_snapshot(0.5, Some(json!({"manual": true})))
            .unwrap();
        assert_eq!(f2.index, 2);
        assert!(f2.is_keyframe);
        assert_eq!(rec.frame_count(), 3);
        assert!((rec.elapsed_secs() - 1.5).abs() < 1e-6);

        let stopped_count = rec.stop().frame_count();
        assert!(!rec.is_recording());
        assert_eq!(stopped_count, 3);
    }

    #[test]
    fn player_step_forward_backward_and_looping() {
        let mut empty = ReplayPlayer::new(ReplayData::new(ReplayHeader::default()));
        assert!(empty.is_finished());
        assert!(empty.current_frame().is_none());
        assert!(empty.step_forward().is_none());
        assert!(empty.step_backward().is_none());
        empty.play();
        assert_eq!(empty.state(), PlaybackState::Stopped);

        let mut player = ReplayPlayer::new(build_sample_replay());
        assert_eq!(player.cursor(), 0);
        assert!(player.step_backward().is_none());

        assert_eq!(player.step_forward().unwrap().index, 1);
        assert_eq!(player.step_forward().unwrap().index, 2);
        assert_eq!(player.step_backward().unwrap().index, 1);

        while player.step_forward().is_some() {}
        assert_eq!(player.cursor(), 5);
        assert!(player.is_finished());

        player.set_looping(true);
        assert!(!player.is_finished());
        assert_eq!(player.step_forward().unwrap().index, 0);
        assert_eq!(player.step_backward().unwrap().index, 5);

        player.stop();
        assert_eq!(player.state(), PlaybackState::Stopped);
        assert_eq!(player.cursor(), 0);
        assert_eq!(player.playhead_secs(), 0.0);
    }

    #[test]
    fn player_advance_handles_speed_pause_and_looping() {
        let mut player = ReplayPlayer::new(build_sample_replay());
        player.set_speed(2.0);
        // Stopped -> emits nothing.
        assert!(player.advance(0.1).is_empty());

        player.play();
        // 0.12s * 2.0 = 0.24s -> crosses frame 1 (0.2s).
        let crossed = player.advance(0.12);
        let indices: Vec<u64> = crossed.iter().map(|f| f.index).collect();
        assert_eq!(indices, vec![1]);

        player.pause();
        assert!(player.advance(0.5).is_empty());

        player.play();
        assert!(player.advance(0.0).is_empty());
        assert!(player.advance(-1.0).is_empty());

        // Advance past the end without looping pauses at final frame.
        let rest = player.advance(1.0);
        assert_eq!(rest.last().unwrap().index, 5);
        assert_eq!(player.state(), PlaybackState::Paused);

        // Looping wraps across end.
        player.stop();
        player.set_speed(1.0);
        player.set_looping(true);
        player.play();
        let wrapped = player.advance(0.75);
        assert!(wrapped.iter().any(|f| f.index == 5));
        assert!(wrapped.iter().any(|f| f.index == 0));
    }

    #[test]
    fn seek_frame_and_seek_time_use_nearest_snapshot() {
        let mut player = ReplayPlayer::new(build_sample_replay());

        // Before snapshot at frame 3 -> falls back to initial_snapshot.
        {
            let plan = player.seek_frame(2).unwrap();
            assert_eq!(plan.target_index, 2);
            assert_eq!(plan.snapshot_frame, None);
            assert_eq!(plan.snapshot, Some(&json!({"hp": 100, "pos": [0, 0, 0]})));
            assert_eq!(plan.replay_from_index, 0);
            assert_eq!(plan.frames_to_replay.len(), 3);
            assert_eq!(plan.iter_deltas().count(), 3);
            assert_eq!(plan.iter_inputs().count(), 3);
        }

        // Exact hit on snapshot keyframe 3 -> no deltas to replay.
        {
            let plan = player.seek_frame(3).unwrap();
            assert_eq!(plan.snapshot_frame, Some(3));
            assert_eq!(plan.snapshot, Some(&json!({"hp": 80, "pos": [3, 0, 0]})));
            assert_eq!(plan.replay_from_index, 4);
            assert!(plan.frames_to_replay.is_empty());
        }

        // After snapshot keyframe 3 -> replays frames 4..=5.
        {
            let plan = player.seek_frame(5).unwrap();
            assert_eq!(plan.snapshot_frame, Some(3));
            assert_eq!(plan.replay_from_index, 4);
            let idxs: Vec<u64> = plan.frames_to_replay.iter().map(|f| f.index).collect();
            assert_eq!(idxs, vec![4, 5]);
        }

        // Out of bounds error.
        assert_eq!(
            player.seek_frame(99),
            Err(ReplayError::InvalidSeekFrame {
                requested: 99,
                frame_count: 6
            })
        );

        // Time seeking clamps at bounds.
        assert_eq!(player.seek_time(-5.0).unwrap().target_index, 0);
        assert_eq!(player.seek_time(10.0).unwrap().target_index, 5);
        assert_eq!(player.seek_time(0.35).unwrap().target_index, 2);

        let mut empty = ReplayPlayer::new(ReplayData::new(ReplayHeader::default()));
        assert_eq!(empty.seek_frame(0), Err(ReplayError::EmptyReplay));
        assert_eq!(empty.seek_time(0.0), Err(ReplayError::EmptyReplay));
    }

    #[test]
    fn validate_rejects_corrupted_replays() {
        let mut data = build_sample_replay();
        data.header.format_version = 999;
        assert_eq!(
            data.validate(),
            Err(ReplayError::UnsupportedVersion {
                found: 999,
                expected: REPLAY_FORMAT_VERSION
            })
        );

        let mut data = build_sample_replay();
        data.frames[2].index = data.frames[1].index;
        assert_eq!(
            data.validate(),
            Err(ReplayError::NonMonotonicFrameIndex {
                prev: 1,
                found: 1,
                at: 2
            })
        );

        let mut data = build_sample_replay();
        data.frames[2].time_secs = 0.0;
        assert!(matches!(
            data.validate(),
            Err(ReplayError::NonMonotonicTime { at: 2, .. })
        ));

        let mut data = build_sample_replay();
        data.frames[1].dt_secs = -0.5;
        assert_eq!(
            data.validate(),
            Err(ReplayError::InvalidDeltaTime {
                dt: -0.5,
                at: Some(1)
            })
        );
    }

    #[test]
    fn serde_json_roundtrip_all_variants() {
        let mut rec = ReplayRecorder::new(ReplayHeader::new("roundtrip", 1.0 / 60.0));
        rec.start_with_state(&json!({"level": 1})).unwrap();

        rec.record_input(InputEvent::KeyDown {
            key: "Space".into(),
        });
        rec.record_input(InputEvent::KeyUp {
            key: "Space".into(),
        });
        rec.record_input(InputEvent::PointerMove {
            position: Vec2::new(120.0, 240.0),
            delta: Vec2::new(-3.5, 4.25),
        });
        rec.record_input(InputEvent::PointerButton {
            button: 0,
            pressed: true,
        });
        rec.record_input(InputEvent::Scroll {
            delta: Vec2::new(0.0, -1.0),
        });
        rec.record_input(InputEvent::Axis {
            name: "move_x".into(),
            value: 0.75,
        });
        rec.record_input(InputEvent::Custom {
            kind: "gesture".into(),
            payload: json!({"fingers": 2}),
        });

        rec.record_delta(StateDelta::SetTransform {
            entity: 42,
            delta: TransformDelta {
                position: Some(Vec3::new(1.0, 2.0, 3.0)),
                rotation: Some(Quat::from_xyzw(0.0, 0.0, 0.0, 1.0)),
                scale: Some(Vec3::splat(2.0)),
            },
        });
        rec.record_delta(StateDelta::SetProperty {
            entity: 42,
            key: "alive".into(),
            value: json!(true),
        });
        rec.record_delta(StateDelta::RemoveProperty {
            entity: 42,
            key: "temp".into(),
        });
        rec.record_delta(StateDelta::SpawnEntity {
            entity: 99,
            tag: "bullet".into(),
        });
        rec.record_delta(StateDelta::DespawnEntity { entity: 10 });
        rec.record_delta(StateDelta::Custom {
            kind: "score".into(),
            payload: json!(1250),
        });

        rec.commit_frame(1.0 / 60.0).unwrap();
        let original = rec.finish();

        let json = original.to_json().unwrap();
        let decoded = ReplayData::from_json(&json).unwrap();
        assert_eq!(original, decoded);

        let bytes = original.to_json_bytes().unwrap();
        let from_bytes = ReplayData::from_json_bytes(&bytes).unwrap();
        assert_eq!(original, from_bytes);

        let player = ReplayPlayer::from_json(&json).unwrap();
        assert_eq!(player.data(), &original);
    }

    #[test]
    fn frame_by_number_and_transform_delta_helpers() {
        let data = build_sample_replay();
        assert_eq!(data.frame_by_number(4).unwrap().index, 4);
        assert!(data.frame_by_number(99).is_none());
        assert_eq!(data.nearest_keyframe_index(2), Some(0));
        assert_eq!(data.nearest_keyframe_index(5), Some(3));
        assert!(TransformDelta::default().is_empty());
        assert!(ReplayFrame::new(0, 0.0, 0.1).is_empty());
    }
}
