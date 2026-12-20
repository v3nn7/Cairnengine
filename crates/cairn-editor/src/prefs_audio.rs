//! Unity-style Project Audio Settings preferences for the Cairn editor.
//!
//! Provides [`AudioPrefs`], a serializable configuration struct with
//! `#[serde(default)]` resilience, range validation, default reset, and
//! presets matching `cairn-audio` / `cairn-sound` mixer defaults.

use serde::{Deserialize, Serialize};

/// Minimum normalized bus volume (`0.0` = silent).
pub const MIN_VOLUME: f32 = 0.0;
/// Maximum normalized bus volume (`2.0` = +6 dB boost).
pub const MAX_VOLUME: f32 = 2.0;

/// Minimum supported output sample rate in Hz.
pub const MIN_SAMPLE_RATE: u32 = 8_000;
/// Maximum supported output sample rate in Hz.
pub const MAX_SAMPLE_RATE: u32 = 192_000;
/// Default output sample rate in Hz.
pub const DEFAULT_SAMPLE_RATE: u32 = 48_000;
/// Common project sample rate presets in Hz.
pub const SAMPLE_RATE_PRESETS: &[u32] = &[22_050, 44_100, 48_000, 96_000, 192_000];

/// Minimum DSP audio buffer size in sample frames.
pub const MIN_BUFFER_FRAMES: u32 = 64;
/// Maximum DSP audio buffer size in sample frames.
pub const MAX_BUFFER_FRAMES: u32 = 4_096;
/// Default DSP audio buffer size in sample frames ("Good Latency").
pub const DEFAULT_BUFFER_FRAMES: u32 = 512;
/// Common Unity-style DSP buffer size presets in sample frames.
pub const BUFFER_FRAME_PRESETS: &[u32] = &[256, 512, 1_024, 2_048];

/// Minimum simultaneous active audio voice limit.
pub const MIN_MAX_VOICES: u32 = 1;
/// Maximum simultaneous active audio voice limit.
pub const MAX_MAX_VOICES: u32 = 512;
/// Default simultaneous active audio voice limit.
pub const DEFAULT_MAX_VOICES: u32 = 64;

/// Minimum Doppler pitch-shift scale factor (`0.0` disables Doppler).
pub const MIN_DOPPLER_FACTOR: f32 = 0.0;
/// Maximum Doppler pitch-shift scale factor.
pub const MAX_DOPPLER_FACTOR: f32 = 5.0;
/// Default Doppler pitch-shift scale factor.
pub const DEFAULT_DOPPLER_FACTOR: f32 = 1.0;

/// Maximum worker thread count allowed for parallel audio mixing.
pub const MAX_PARALLEL_MIX_THREADS: usize = 64;

/// Unity-style Project Audio Settings for the Cairn editor and runtime mixer.
///
/// Annotated with `#[serde(default)]` so missing fields in older project files
/// seamlessly fall back to [`Default`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioPrefs {
    /// Master output volume multiplier in `[0.0, 2.0]` (`1.0` = unity).
    pub master_volume: f32,
    /// Music bus volume multiplier in `[0.0, 2.0]` (`1.0` = unity).
    pub music_volume: f32,
    /// Sound effects bus volume multiplier in `[0.0, 2.0]` (`1.0` = unity).
    pub sfx_volume: f32,
    /// Voice/dialogue bus volume multiplier in `[0.0, 2.0]` (`1.0` = unity).
    pub voice_volume: f32,
    /// Ambient/environment bus volume multiplier in `[0.0, 2.0]` (`1.0` = unity).
    pub ambient_volume: f32,
    /// Global editor/preview audio mute toggle.
    pub muted: bool,
    /// Output mixing sample rate in Hz (`8_000..=192_000`, default `48_000`).
    pub sample_rate: u32,
    /// DSP mix buffer size in sample frames (`64..=4096`, default `512`).
    pub buffer_frames: u32,
    /// Maximum simultaneous virtual/real audio voices (`1..=512`, default `64`).
    pub max_voices: u32,
    /// Global 3D Doppler pitch-shift scale factor (`0.0..=5.0`, default `1.0`).
    pub doppler_factor: f32,
    /// Worker threads for parallel voice mixing (`0` = automatic hardware concurrency).
    pub parallel_mix_threads: usize,
}

impl Default for AudioPrefs {
    fn default() -> Self {
        Self {
            master_volume: 1.0,
            music_volume: 1.0,
            sfx_volume: 1.0,
            voice_volume: 1.0,
            ambient_volume: 1.0,
            muted: false,
            sample_rate: DEFAULT_SAMPLE_RATE,
            buffer_frames: DEFAULT_BUFFER_FRAMES,
            max_voices: DEFAULT_MAX_VOICES,
            doppler_factor: DEFAULT_DOPPLER_FACTOR,
            parallel_mix_threads: 0,
        }
    }
}

impl AudioPrefs {
    /// Creates a new [`AudioPrefs`] populated with default values.
    pub fn new() -> Self {
        Self::default()
    }

    /// Clamps all numeric settings into valid ranges and replaces non-finite
    /// floating-point values (`NaN`, `±inf`) with their defaults.
    pub fn validate(&mut self) {
        let defaults = Self::default();
        let volumes = [
            (&mut self.master_volume, defaults.master_volume),
            (&mut self.music_volume, defaults.music_volume),
            (&mut self.sfx_volume, defaults.sfx_volume),
            (&mut self.voice_volume, defaults.voice_volume),
            (&mut self.ambient_volume, defaults.ambient_volume),
        ];
        for (field, fallback) in volumes {
            *field = sanitize_f32(*field, MIN_VOLUME, MAX_VOLUME, fallback);
        }

        self.sample_rate = self.sample_rate.clamp(MIN_SAMPLE_RATE, MAX_SAMPLE_RATE);
        self.buffer_frames = self
            .buffer_frames
            .clamp(MIN_BUFFER_FRAMES, MAX_BUFFER_FRAMES);
        self.max_voices = self.max_voices.clamp(MIN_MAX_VOICES, MAX_MAX_VOICES);
        self.doppler_factor = sanitize_f32(
            self.doppler_factor,
            MIN_DOPPLER_FACTOR,
            MAX_DOPPLER_FACTOR,
            defaults.doppler_factor,
        );
        self.parallel_mix_threads = self.parallel_mix_threads.min(MAX_PARALLEL_MIX_THREADS);
    }

    /// Returns a validated copy of these preferences.
    pub fn validated(mut self) -> Self {
        self.validate();
        self
    }

    /// Restores all fields to [`Default`].
    pub fn reset_defaults(&mut self) {
        *self = Self::default();
    }

    /// Returns `true` if any field differs from [`Default`].
    pub fn is_modified_from_default(&self) -> bool {
        *self != Self::default()
    }

    /// Returns the effective master gain, returning `0.0` when [`Self::muted`] is set.
    #[inline]
    pub fn effective_master_volume(&self) -> f32 {
        if self.muted {
            0.0
        } else {
            sanitize_f32(self.master_volume, MIN_VOLUME, MAX_VOLUME, 1.0)
        }
    }

    /// Resolves [`Self::parallel_mix_threads`] into a concrete thread count (`>= 1`),
    /// detecting hardware concurrency when configured to `0` (automatic).
    pub fn effective_mix_threads(&self) -> usize {
        if self.parallel_mix_threads == 0 {
            std::thread::available_parallelism()
                .map(usize::from)
                .unwrap_or(1)
                .clamp(1, MAX_PARALLEL_MIX_THREADS)
        } else {
            self.parallel_mix_threads.min(MAX_PARALLEL_MIX_THREADS)
        }
    }

    /// Returns the approximate single-buffer DSP latency in milliseconds.
    pub fn estimated_latency_ms(&self) -> f32 {
        let rate = self.sample_rate.clamp(MIN_SAMPLE_RATE, MAX_SAMPLE_RATE) as f32;
        let frames = self
            .buffer_frames
            .clamp(MIN_BUFFER_FRAMES, MAX_BUFFER_FRAMES) as f32;
        (frames / rate) * 1000.0
    }
}

#[inline]
fn sanitize_f32(value: f32, min: f32, max: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        fallback
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_values_are_valid() {
        let mut prefs = AudioPrefs::default();
        assert_eq!(prefs, AudioPrefs::new());
        assert_eq!(prefs.master_volume, 1.0);
        assert_eq!(prefs.music_volume, 1.0);
        assert_eq!(prefs.sfx_volume, 1.0);
        assert_eq!(prefs.voice_volume, 1.0);
        assert_eq!(prefs.ambient_volume, 1.0);
        assert!(!prefs.muted);
        assert_eq!(prefs.sample_rate, DEFAULT_SAMPLE_RATE);
        assert_eq!(prefs.buffer_frames, DEFAULT_BUFFER_FRAMES);
        assert_eq!(prefs.max_voices, DEFAULT_MAX_VOICES);
        assert_eq!(prefs.doppler_factor, DEFAULT_DOPPLER_FACTOR);
        assert_eq!(prefs.parallel_mix_threads, 0);
        assert!(!prefs.is_modified_from_default());

        let snapshot = prefs.clone();
        prefs.validate();
        assert_eq!(prefs, snapshot);
    }

    #[test]
    fn validate_clamps_out_of_range_and_non_finite_values() {
        let defaults = AudioPrefs::default();
        let mut prefs = AudioPrefs {
            master_volume: -0.5,
            music_volume: 4.5,
            sfx_volume: f32::NAN,
            voice_volume: f32::INFINITY,
            ambient_volume: f32::NEG_INFINITY,
            muted: true,
            sample_rate: 1_000,
            buffer_frames: 16,
            max_voices: 0,
            doppler_factor: f32::NAN,
            parallel_mix_threads: 512,
        };

        prefs.validate();

        assert_eq!(prefs.master_volume, MIN_VOLUME);
        assert_eq!(prefs.music_volume, MAX_VOLUME);
        assert_eq!(prefs.sfx_volume, defaults.sfx_volume);
        assert_eq!(prefs.voice_volume, defaults.voice_volume);
        assert_eq!(prefs.ambient_volume, defaults.ambient_volume);
        assert!(prefs.muted);
        assert_eq!(prefs.sample_rate, MIN_SAMPLE_RATE);
        assert_eq!(prefs.buffer_frames, MIN_BUFFER_FRAMES);
        assert_eq!(prefs.max_voices, MIN_MAX_VOICES);
        assert_eq!(prefs.doppler_factor, defaults.doppler_factor);
        assert_eq!(prefs.parallel_mix_threads, MAX_PARALLEL_MIX_THREADS);

        let mut high = AudioPrefs {
            sample_rate: 999_999,
            buffer_frames: 65_536,
            max_voices: 2_048,
            doppler_factor: 25.0,
            ..AudioPrefs::default()
        }
        .validated();
        assert_eq!(high.sample_rate, MAX_SAMPLE_RATE);
        assert_eq!(high.buffer_frames, MAX_BUFFER_FRAMES);
        assert_eq!(high.max_voices, MAX_MAX_VOICES);
        assert_eq!(high.doppler_factor, MAX_DOPPLER_FACTOR);

        high.doppler_factor = -3.0;
        high.validate();
        assert_eq!(high.doppler_factor, MIN_DOPPLER_FACTOR);
    }

    #[test]
    fn reset_defaults_restores_all_fields() {
        let mut prefs = AudioPrefs {
            master_volume: 0.4,
            music_volume: 0.25,
            sfx_volume: 0.8,
            voice_volume: 1.2,
            ambient_volume: 0.6,
            muted: true,
            sample_rate: 44_100,
            buffer_frames: 1_024,
            max_voices: 128,
            doppler_factor: 2.5,
            parallel_mix_threads: 4,
        };

        assert!(prefs.is_modified_from_default());
        prefs.reset_defaults();
        assert_eq!(prefs, AudioPrefs::default());
        assert!(!prefs.is_modified_from_default());
    }

    #[test]
    fn serde_roundtrip_and_missing_fields_use_defaults() {
        let prefs = AudioPrefs {
            master_volume: 0.75,
            music_volume: 0.5,
            sfx_volume: 0.9,
            voice_volume: 1.1,
            ambient_volume: 0.3,
            muted: true,
            sample_rate: 96_000,
            buffer_frames: 256,
            max_voices: 32,
            doppler_factor: 1.5,
            parallel_mix_threads: 2,
        };

        let json = serde_json::to_string(&prefs).expect("serialize AudioPrefs");
        let roundtrip: AudioPrefs = serde_json::from_str(&json).expect("deserialize AudioPrefs");
        assert_eq!(roundtrip, prefs);

        let from_empty: AudioPrefs =
            serde_json::from_str("{}").expect("empty object uses defaults");
        assert_eq!(from_empty, AudioPrefs::default());

        let partial: AudioPrefs =
            serde_json::from_str(r#"{"muted":true,"sample_rate":44100}"#).expect("partial json");
        assert!(partial.muted);
        assert_eq!(partial.sample_rate, 44_100);
        assert_eq!(partial.master_volume, 1.0);
        assert_eq!(partial.buffer_frames, DEFAULT_BUFFER_FRAMES);
        assert_eq!(partial.max_voices, DEFAULT_MAX_VOICES);
        assert_eq!(partial.doppler_factor, DEFAULT_DOPPLER_FACTOR);
        assert_eq!(partial.parallel_mix_threads, 0);
    }

    #[test]
    fn effective_helpers_compute_expected_values() {
        let mut prefs = AudioPrefs {
            master_volume: 0.8,
            muted: false,
            parallel_mix_threads: 0,
            sample_rate: 48_000,
            buffer_frames: 512,
            ..AudioPrefs::default()
        };

        assert_eq!(prefs.effective_master_volume(), 0.8);
        assert!(prefs.effective_mix_threads() >= 1);
        assert!(prefs.effective_mix_threads() <= MAX_PARALLEL_MIX_THREADS);

        let expected_ms = (512.0 / 48_000.0) * 1000.0;
        assert!((prefs.estimated_latency_ms() - expected_ms).abs() < 1e-4);

        prefs.muted = true;
        prefs.parallel_mix_threads = 4;
        assert_eq!(prefs.effective_master_volume(), 0.0);
        assert_eq!(prefs.effective_mix_threads(), 4);
    }
}
