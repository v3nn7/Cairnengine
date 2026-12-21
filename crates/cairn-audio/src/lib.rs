//! Self-contained spatial audio mixing and DSP library for Cairn Engine.
//!
//! Built as an independent dynamic library (`cairn_audio.dll`).

use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::f32::consts::{FRAC_PI_2, TAU};

/// Default audio mixing sample rate in Hz.
pub const DEFAULT_SAMPLE_RATE: f32 = 48_000.0;

/// Minimum distance clamped to prevent division by zero in rolloff calculations.
const MIN_DISTANCE_FLOOR: f32 = 1e-4;

/// Returns the ABI version of the `cairn_audio` dynamic library.
#[unsafe(no_mangle)]
pub extern "C" fn cairn_audio_abi_version() -> u32 {
    1
}

/// Logical mixing bus identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[repr(u8)]
pub enum AudioBusId {
    Master = 0,
    Music = 1,
    Sfx = 2,
    Voice = 3,
    Ambient = 4,
}

impl AudioBusId {
    /// Total number of mixing buses.
    pub const COUNT: usize = 5;

    /// Ordered list of all mixing buses.
    pub const ALL: [Self; Self::COUNT] = [
        Self::Master,
        Self::Music,
        Self::Sfx,
        Self::Voice,
        Self::Ambient,
    ];

    /// Array index corresponding to this bus.
    #[inline]
    pub const fn index(self) -> usize {
        self as usize
    }
}

/// 3D listener pose used for distance attenuation and stereo panning.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AudioListener3D {
    pub position: Vec3,
    pub forward: Vec3,
    pub up: Vec3,
}

impl AudioListener3D {
    /// Creates a new listener at `position` oriented along `forward` and `up`.
    pub const fn new(position: Vec3, forward: Vec3, up: Vec3) -> Self {
        Self {
            position,
            forward,
            up,
        }
    }

    /// Returns a unit-length forward vector, defaulting to `Vec3::NEG_Z` if degenerate.
    pub fn normalized_forward(&self) -> Vec3 {
        let forward = self.forward.normalize_or_zero();
        if forward.length_squared() > 0.0 {
            forward
        } else {
            Vec3::NEG_Z
        }
    }

    /// Returns a unit-length right vector derived from `forward.cross(up)`.
    pub fn right(&self) -> Vec3 {
        let forward = self.normalized_forward();
        let up = self.up.normalize_or_zero();
        let safe_up = if up.length_squared() > 0.0 {
            up
        } else {
            Vec3::Y
        };
        let right = forward.cross(safe_up).normalize_or_zero();
        if right.length_squared() > 0.0 {
            right
        } else {
            let fallback_up = if forward.y.abs() < 0.99 {
                Vec3::Y
            } else {
                Vec3::X
            };
            forward.cross(fallback_up).normalize_or_zero()
        }
    }
}

impl Default for AudioListener3D {
    fn default() -> Self {
        Self {
            position: Vec3::ZERO,
            forward: Vec3::NEG_Z,
            up: Vec3::Y,
        }
    }
}

/// Active or queued audio voice descriptor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioVoice {
    pub id: u64,
    pub bus: AudioBusId,
    pub position: Vec3,
    pub gain: f32,
    pub pitch: f32,
    pub min_distance: f32,
    pub max_distance: f32,
    pub spatial: bool,
    pub looping: bool,
    pub playing: bool,
}

impl AudioVoice {
    /// Creates a new playing voice routed to `bus` with sensible spatial defaults.
    pub fn new(id: u64, bus: AudioBusId) -> Self {
        Self {
            id,
            bus,
            position: Vec3::ZERO,
            gain: 1.0,
            pitch: 1.0,
            min_distance: 1.0,
            max_distance: 50.0,
            spatial: true,
            looping: false,
            playing: true,
        }
    }
}

impl Default for AudioVoice {
    fn default() -> Self {
        Self::new(0, AudioBusId::Sfx)
    }
}

/// Computed left/right linear gain pair.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct StereoGain {
    pub left: f32,
    pub right: f32,
}

impl StereoGain {
    /// Silent stereo gain (`0.0`, `0.0`).
    pub const ZERO: Self = Self {
        left: 0.0,
        right: 0.0,
    };

    /// Unity stereo gain (`1.0`, `1.0`).
    pub const UNITY: Self = Self {
        left: 1.0,
        right: 1.0,
    };

    /// Constructs a stereo gain pair.
    #[inline]
    pub const fn new(left: f32, right: f32) -> Self {
        Self { left, right }
    }

    /// Returns a scaled copy of this stereo gain.
    #[inline]
    pub fn scale(self, factor: f32) -> Self {
        Self {
            left: self.left * factor,
            right: self.right * factor,
        }
    }

    /// Returns `true` if both channels are zero (or below floating-point silence).
    #[inline]
    pub fn is_silent(self) -> bool {
        self.left <= 0.0 && self.right <= 0.0
    }
}

impl Default for StereoGain {
    fn default() -> Self {
        Self::UNITY
    }
}

/// Per-channel one-pole RC low-pass filter for distance occlusion and air absorption.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct OnePoleLowPass {
    alpha: f32,
    prev_left: f32,
    prev_right: f32,
}

impl OnePoleLowPass {
    /// Creates a filter configured for `cutoff_hz` at `sample_rate` Hz.
    pub fn new(cutoff_hz: f32, sample_rate: f32) -> Self {
        let mut filter = Self::default();
        filter.set_cutoff(cutoff_hz, sample_rate);
        filter
    }

    /// Creates a filter directly from a smoothing coefficient `alpha` in `[0.0, 1.0]`.
    ///
    /// Values near `0.0` apply heavy smoothing; `1.0` passes the signal unchanged.
    pub fn from_alpha(alpha: f32) -> Self {
        let clamped = if alpha.is_finite() {
            alpha.clamp(0.0, 1.0)
        } else {
            1.0
        };
        Self {
            alpha: clamped,
            prev_left: 0.0,
            prev_right: 0.0,
        }
    }

    /// Recomputes the smoothing coefficient for `cutoff_hz` at `sample_rate` Hz.
    pub fn set_cutoff(&mut self, cutoff_hz: f32, sample_rate: f32) {
        if !cutoff_hz.is_finite() || !sample_rate.is_finite() || sample_rate <= 0.0 {
            self.alpha = 1.0;
            return;
        }
        if cutoff_hz <= 0.0 {
            self.alpha = 0.0;
            return;
        }
        if cutoff_hz >= sample_rate * 0.5 {
            self.alpha = 1.0;
            return;
        }
        self.alpha = (1.0 - (-TAU * cutoff_hz / sample_rate).exp()).clamp(0.0, 1.0);
    }

    /// Returns the current smoothing coefficient `alpha`.
    #[inline]
    pub const fn alpha(&self) -> f32 {
        self.alpha
    }

    /// Maps a source distance to an occlusion cutoff frequency between `20_000 Hz` and `600 Hz`.
    pub fn cutoff_for_distance(distance: f32, min_distance: f32, max_distance: f32) -> f32 {
        const NEAR_CUTOFF_HZ: f32 = 20_000.0;
        const FAR_CUTOFF_HZ: f32 = 600.0;

        if !distance.is_finite() {
            return FAR_CUTOFF_HZ;
        }
        let min_d = min_distance.max(MIN_DISTANCE_FLOOR);
        let max_d = max_distance.max(min_d);
        if distance <= min_d || (max_d - min_d) <= f32::EPSILON {
            return NEAR_CUTOFF_HZ;
        }
        let t = ((distance - min_d) / (max_d - min_d)).clamp(0.0, 1.0);
        // Logarithmic interpolation feels perceptually linear in pitch/frequency.
        NEAR_CUTOFF_HZ * (FAR_CUTOFF_HZ / NEAR_CUTOFF_HZ).powf(t)
    }

    /// Filters a single left-channel sample.
    #[inline]
    pub fn process_left(&mut self, sample: f32) -> f32 {
        let input = sanitize_sample(sample);
        self.prev_left += self.alpha * (input - self.prev_left);
        self.prev_left
    }

    /// Filters a single right-channel sample.
    #[inline]
    pub fn process_right(&mut self, sample: f32) -> f32 {
        let input = sanitize_sample(sample);
        self.prev_right += self.alpha * (input - self.prev_right);
        self.prev_right
    }

    /// Filters a stereo sample pair `(left, right)`.
    #[inline]
    pub fn process_stereo(&mut self, left: f32, right: f32) -> (f32, f32) {
        (self.process_left(left), self.process_right(right))
    }

    /// Filters an interleaved stereo buffer (`[L0, R0, L1, R1, ...]`) in place.
    pub fn process_interleaved_f32(&mut self, buffer: &mut [f32]) {
        for frame in buffer.as_chunks_mut::<2>().0 {
            frame[0] = self.process_left(frame[0]);
            frame[1] = self.process_right(frame[1]);
        }
    }

    /// Clears internal filter state to zero.
    pub fn reset(&mut self) {
        self.prev_left = 0.0;
        self.prev_right = 0.0;
    }
}

impl Default for OnePoleLowPass {
    fn default() -> Self {
        Self {
            alpha: 1.0,
            prev_left: 0.0,
            prev_right: 0.0,
        }
    }
}

/// Spatial audio mixer with per-bus gain, muting, and interleaved stereo rendering.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioMixer {
    pub bus_volumes: [f32; AudioBusId::COUNT],
    pub bus_muted: [bool; AudioBusId::COUNT],
    pub muted: bool,
    pub listener: AudioListener3D,
    pub sample_rate: f32,
    voices: Vec<AudioVoice>,
}

impl AudioMixer {
    /// Creates a new mixer operating at `sample_rate` Hz with unity bus gains.
    pub fn new(sample_rate: f32) -> Self {
        let safe_rate = if sample_rate.is_finite() && sample_rate > 0.0 {
            sample_rate
        } else {
            DEFAULT_SAMPLE_RATE
        };
        Self {
            bus_volumes: [1.0; AudioBusId::COUNT],
            bus_muted: [false; AudioBusId::COUNT],
            muted: false,
            listener: AudioListener3D::default(),
            sample_rate: safe_rate,
            voices: Vec::new(),
        }
    }

    /// Registers a voice and marks it as playing, replacing any existing voice with the same ID.
    pub fn play_voice(&mut self, mut voice: AudioVoice) -> u64 {
        let id = voice.id;
        voice.playing = true;
        if let Some(existing) = self.voices.iter_mut().find(|v| v.id == id) {
            *existing = voice;
        } else {
            self.voices.push(voice);
        }
        id
    }

    /// Stops and removes the voice with the given `id`. Returns `true` if a voice was removed.
    pub fn stop_voice(&mut self, id: u64) -> bool {
        if let Some(idx) = self.voices.iter().position(|v| v.id == id) {
            let _ = self.voices.swap_remove(idx);
            true
        } else {
            false
        }
    }

    /// Sets the linear volume of `bus`, clamping negative or non-finite values to `0.0`.
    pub fn set_bus_volume(&mut self, bus: AudioBusId, volume: f32) {
        self.bus_volumes[bus.index()] = sanitize_gain(volume);
    }

    /// Returns the configured linear volume of `bus`.
    #[inline]
    pub fn get_bus_volume(&self, bus: AudioBusId) -> f32 {
        self.bus_volumes[bus.index()]
    }

    /// Mutes or unmutes an individual mixing bus.
    pub fn set_bus_muted(&mut self, bus: AudioBusId, muted: bool) {
        self.bus_muted[bus.index()] = muted;
    }

    /// Returns whether an individual mixing bus is muted.
    #[inline]
    pub fn is_bus_muted(&self, bus: AudioBusId) -> bool {
        self.bus_muted[bus.index()]
    }

    /// Sets the global master mute flag.
    pub fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
    }

    /// Returns the global master mute flag.
    #[inline]
    pub const fn is_muted(&self) -> bool {
        self.muted
    }

    /// Returns the effective linear gain for `bus`, accounting for `Master` volume and muting.
    pub fn effective_bus_gain(&self, bus: AudioBusId) -> f32 {
        let master_idx = AudioBusId::Master.index();
        let bus_idx = bus.index();
        if self.muted || self.bus_muted[master_idx] || self.bus_muted[bus_idx] {
            return 0.0;
        }
        let master_vol = sanitize_gain(self.bus_volumes[master_idx]);
        if bus == AudioBusId::Master {
            master_vol
        } else {
            master_vol * sanitize_gain(self.bus_volumes[bus_idx])
        }
    }

    /// Updates the 3D listener pose.
    pub fn set_listener(&mut self, listener: AudioListener3D) {
        self.listener = listener;
    }

    /// Returns a slice of all registered voices.
    #[inline]
    pub fn voices(&self) -> &[AudioVoice] {
        &self.voices
    }

    /// Looks up a voice by ID.
    pub fn voice(&self, id: u64) -> Option<&AudioVoice> {
        self.voices.iter().find(|v| v.id == id)
    }

    /// Looks up a mutable voice by ID.
    pub fn voice_mut(&mut self, id: u64) -> Option<&mut AudioVoice> {
        self.voices.iter_mut().find(|v| v.id == id)
    }

    /// Returns the number of voices currently marked as playing.
    pub fn active_voice_count(&self) -> usize {
        self.voices.iter().filter(|v| v.playing).count()
    }

    /// Removes all registered voices.
    pub fn clear_voices(&mut self) {
        self.voices.clear();
    }

    /// Computes final stereo gain for `voice`, combining bus attenuation, mute state,
    /// inverse-distance rolloff, and equal-power panning relative to `self.listener`.
    pub fn compute_spatial_gain(&self, voice: &AudioVoice) -> StereoGain {
        if !voice.playing {
            return StereoGain::ZERO;
        }
        let bus_gain = self.effective_bus_gain(voice.bus);
        let voice_gain = sanitize_gain(voice.gain);
        let base_gain = voice_gain * bus_gain;
        if base_gain <= 0.0 {
            return StereoGain::ZERO;
        }

        if !voice.spatial {
            return StereoGain::new(base_gain, base_gain);
        }

        let offset = voice.position - self.listener.position;
        let distance = offset.length();
        let attenuation =
            inverse_distance_attenuation(distance, voice.min_distance, voice.max_distance);
        if attenuation <= 0.0 {
            return StereoGain::ZERO;
        }

        let pan = if distance > 1e-6 && distance.is_finite() {
            let dir = offset / distance;
            let right = self.listener.right();
            dir.dot(right).clamp(-1.0, 1.0)
        } else {
            0.0
        };

        // Equal-power panning across [-1, 1] -> [0, pi/2].
        let angle = (pan + 1.0) * 0.5 * FRAC_PI_2;
        let pan_left = angle.cos().max(0.0);
        let pan_right = angle.sin().max(0.0);
        let total = base_gain * attenuation;

        StereoGain::new(total * pan_left, total * pan_right)
    }

    /// Mixes all playing voices into an interleaved stereo `f32` buffer (`[L0, R0, L1, R1, ...]`).
    ///
    /// The buffer is cleared first. For each playing voice with non-zero gain and each stereo
    /// frame index, `sample_fn(voice, frame_index)` supplies the mono input sample.
    /// Final mixed output samples are clamped to `[-1.0, 1.0]`.
    pub fn mix_interleaved_f32<F>(&self, output: &mut [f32], mut sample_fn: F)
    where
        F: FnMut(&AudioVoice, usize) -> f32,
    {
        output.fill(0.0);
        if output.len() < 2 || self.muted {
            return;
        }

        let frame_count = output.len() / 2;
        for voice in &self.voices {
            let gain = self.compute_spatial_gain(voice);
            if gain.is_silent() {
                continue;
            }
            for frame_idx in 0..frame_count {
                let sample = sanitize_sample(sample_fn(voice, frame_idx));
                let out_idx = frame_idx * 2;
                output[out_idx] += sample * gain.left;
                output[out_idx + 1] += sample * gain.right;
            }
        }

        for sample in output.iter_mut() {
            *sample = sanitize_sample(*sample).clamp(-1.0, 1.0);
        }
    }

    /// Returns the default worker thread count for parallel mixing, falling back to `1`.
    pub fn default_thread_count() -> usize {
        std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1)
    }

    /// Mixes all playing voices into an interleaved stereo `f32` buffer using up to `threads`
    /// worker threads via [`std::thread::scope`].
    ///
    /// Falls back cleanly to [`Self::mix_interleaved_f32`] when `threads <= 1`,
    /// `output.len() < 512`, or `self.voices.len() <= 1`. Otherwise, active (non-silent) voices
    /// are split in voice order across worker threads into thread-local interleaved scratch
    /// buffers, summed deterministically in voice order, sanitized for NaN/inf, and clamped to
    /// `[-1.0, 1.0]`.
    pub fn mix_interleaved_f32_parallel<F>(&self, output: &mut [f32], threads: usize, sample_fn: F)
    where
        F: Fn(&AudioVoice, usize) -> f32 + Sync,
    {
        if threads <= 1 || output.len() < 512 || self.voices.len() <= 1 || self.muted {
            self.mix_interleaved_f32(output, sample_fn);
            return;
        }

        let active: Vec<(&AudioVoice, StereoGain)> = self
            .voices
            .iter()
            .filter_map(|voice| {
                let gain = self.compute_spatial_gain(voice);
                if gain.is_silent() {
                    None
                } else {
                    Some((voice, gain))
                }
            })
            .collect();

        if active.len() <= 1 {
            self.mix_interleaved_f32(output, sample_fn);
            return;
        }

        let output_len = output.len();
        let frame_count = output_len / 2;
        let worker_count = threads.min(active.len());
        let chunk_size = active.len().div_ceil(worker_count);
        let sample_fn_ref = &sample_fn;

        let partials: Vec<Vec<f32>> = std::thread::scope(|scope| {
            let handles: Vec<_> = active
                .chunks(chunk_size)
                .map(|chunk| {
                    scope.spawn(move || {
                        let mut scratch = vec![0.0_f32; output_len];
                        for &(voice, gain) in chunk {
                            for frame_idx in 0..frame_count {
                                let sample = sanitize_sample(sample_fn_ref(voice, frame_idx));
                                let out_idx = frame_idx * 2;
                                scratch[out_idx] += sample * gain.left;
                                scratch[out_idx + 1] += sample * gain.right;
                            }
                        }
                        scratch
                    })
                })
                .collect();

            handles
                .into_iter()
                .map(|handle| handle.join().expect("audio mixer worker thread panicked"))
                .collect()
        });

        output.fill(0.0);
        for partial in &partials {
            for (dst, &src) in output.iter_mut().zip(partial.iter()) {
                *dst += src;
            }
        }

        for sample in output.iter_mut() {
            *sample = sanitize_sample(*sample).clamp(-1.0, 1.0);
        }
    }
}

impl Default for AudioMixer {
    fn default() -> Self {
        Self::new(DEFAULT_SAMPLE_RATE)
    }
}

/// Computes inverse-distance attenuation clamped between `min_distance` and `max_distance`.
fn inverse_distance_attenuation(distance: f32, min_distance: f32, max_distance: f32) -> f32 {
    if !distance.is_finite() {
        return 0.0;
    }
    let min_d = if min_distance.is_finite() {
        min_distance.max(MIN_DISTANCE_FLOOR)
    } else {
        1.0
    };
    let max_d = if max_distance.is_finite() {
        max_distance.max(min_d)
    } else {
        min_d
    };
    if distance <= min_d {
        1.0
    } else if distance >= max_d {
        0.0
    } else {
        (min_d / distance).clamp(0.0, 1.0)
    }
}

#[inline]
fn sanitize_gain(value: f32) -> f32 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

#[inline]
fn sanitize_sample(sample: f32) -> f32 {
    if sample.is_finite() { sample } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f32 = 1e-4;

    fn approx_eq(a: f32, b: f32, eps: f32) -> bool {
        (a - b).abs() <= eps
    }

    #[test]
    fn abi_version_is_one() {
        assert_eq!(cairn_audio_abi_version(), 1);
    }

    #[test]
    fn bus_volume_and_mute_attenuation() {
        let mut mixer = AudioMixer::default();
        mixer.set_bus_volume(AudioBusId::Master, 0.5);
        mixer.set_bus_volume(AudioBusId::Sfx, 0.4);
        mixer.set_bus_volume(AudioBusId::Music, -1.0); // clamped to 0.0
        mixer.set_bus_volume(AudioBusId::Voice, f32::NAN); // sanitized to 0.0

        assert!(approx_eq(
            mixer.effective_bus_gain(AudioBusId::Master),
            0.5,
            EPS
        ));
        assert!(approx_eq(
            mixer.effective_bus_gain(AudioBusId::Sfx),
            0.2,
            EPS
        ));
        assert!(approx_eq(
            mixer.effective_bus_gain(AudioBusId::Music),
            0.0,
            EPS
        ));
        assert!(approx_eq(
            mixer.effective_bus_gain(AudioBusId::Voice),
            0.0,
            EPS
        ));
        assert!(approx_eq(
            mixer.effective_bus_gain(AudioBusId::Ambient),
            0.5,
            EPS
        ));

        // Individual bus mute
        mixer.set_bus_muted(AudioBusId::Sfx, true);
        assert!(approx_eq(
            mixer.effective_bus_gain(AudioBusId::Sfx),
            0.0,
            EPS
        ));
        assert!(approx_eq(
            mixer.effective_bus_gain(AudioBusId::Ambient),
            0.5,
            EPS
        ));

        // Non-spatial voice reflects bus attenuation
        let mut voice = AudioVoice::new(1, AudioBusId::Ambient);
        voice.spatial = false;
        voice.gain = 0.8;
        let gain = mixer.compute_spatial_gain(&voice);
        assert!(approx_eq(gain.left, 0.4, EPS));
        assert!(approx_eq(gain.right, 0.4, EPS));

        // Global mute silences every bus and voice
        mixer.set_muted(true);
        assert_eq!(mixer.effective_bus_gain(AudioBusId::Master), 0.0);
        assert_eq!(mixer.compute_spatial_gain(&voice), StereoGain::ZERO);

        // Master bus mute also silences child buses
        mixer.set_muted(false);
        mixer.set_bus_muted(AudioBusId::Master, true);
        assert_eq!(mixer.effective_bus_gain(AudioBusId::Ambient), 0.0);
    }

    #[test]
    fn inverse_distance_rolloff_behaviour() {
        let mut mixer = AudioMixer::default();
        mixer.set_listener(AudioListener3D::new(Vec3::ZERO, Vec3::NEG_Z, Vec3::Y));

        let mut voice = AudioVoice::new(10, AudioBusId::Sfx);
        voice.min_distance = 2.0;
        voice.max_distance = 20.0;
        voice.gain = 1.0;

        // Place directly ahead (-Z) so panning is centered.
        let center_factor = std::f32::consts::FRAC_1_SQRT_2;

        // Inside min_distance: full gain (1.0).
        voice.position = Vec3::new(0.0, 0.0, -1.0);
        let g_near = mixer.compute_spatial_gain(&voice);
        assert!(approx_eq(g_near.left, center_factor, EPS));
        assert!(approx_eq(g_near.right, center_factor, EPS));

        // At 2x min_distance (4.0): half gain (0.5).
        voice.position = Vec3::new(0.0, 0.0, -4.0);
        let g_mid = mixer.compute_spatial_gain(&voice);
        assert!(approx_eq(g_mid.left, center_factor * 0.5, EPS));
        assert!(approx_eq(g_mid.right, center_factor * 0.5, EPS));

        // At 4x min_distance (8.0): quarter gain (0.25).
        voice.position = Vec3::new(0.0, 0.0, -8.0);
        let g_far = mixer.compute_spatial_gain(&voice);
        assert!(approx_eq(g_far.left, center_factor * 0.25, EPS));
        assert!(approx_eq(g_far.right, center_factor * 0.25, EPS));

        // At and beyond max_distance: silent.
        voice.position = Vec3::new(0.0, 0.0, -20.0);
        assert_eq!(mixer.compute_spatial_gain(&voice), StereoGain::ZERO);
        voice.position = Vec3::new(0.0, 0.0, -50.0);
        assert_eq!(mixer.compute_spatial_gain(&voice), StereoGain::ZERO);
    }

    #[test]
    fn stereo_panning_relative_to_listener_orientation() {
        let mut mixer = AudioMixer::default();
        // Default right-handed pose: forward = -Z, up = +Y => right = +X.
        mixer.set_listener(AudioListener3D::new(Vec3::ZERO, Vec3::NEG_Z, Vec3::Y));

        let mut voice = AudioVoice::new(1, AudioBusId::Sfx);
        voice.min_distance = 10.0;
        voice.max_distance = 100.0;

        // Hard right (+X).
        voice.position = Vec3::new(5.0, 0.0, 0.0);
        let right_gain = mixer.compute_spatial_gain(&voice);
        assert!(right_gain.left < 1e-3);
        assert!(approx_eq(right_gain.right, 1.0, EPS));

        // Hard left (-X).
        voice.position = Vec3::new(-5.0, 0.0, 0.0);
        let left_gain = mixer.compute_spatial_gain(&voice);
        assert!(approx_eq(left_gain.left, 1.0, EPS));
        assert!(left_gain.right < 1e-3);

        // Rotate listener 90 deg left to face -X => new right is -Z.
        mixer.set_listener(AudioListener3D::new(Vec3::ZERO, Vec3::NEG_X, Vec3::Y));
        voice.position = Vec3::new(0.0, 0.0, -5.0);
        let rotated_right = mixer.compute_spatial_gain(&voice);
        assert!(rotated_right.left < 1e-3);
        assert!(approx_eq(rotated_right.right, 1.0, EPS));

        voice.position = Vec3::new(0.0, 0.0, 5.0);
        let rotated_left = mixer.compute_spatial_gain(&voice);
        assert!(approx_eq(rotated_left.left, 1.0, EPS));
        assert!(rotated_left.right < 1e-3);

        // Coincident with listener: equal-power centered.
        voice.position = Vec3::ZERO;
        let center_gain = mixer.compute_spatial_gain(&voice);
        assert!(approx_eq(center_gain.left, center_gain.right, EPS));
        assert!(approx_eq(
            center_gain.left * center_gain.left + center_gain.right * center_gain.right,
            1.0,
            EPS
        ));
    }

    #[test]
    fn one_pole_low_pass_smoothing_and_occlusion_curve() {
        let mut filter = OnePoleLowPass::new(500.0, 48_000.0);
        assert!(filter.alpha() > 0.0 && filter.alpha() < 0.2);

        // Step response approaches 1.0 monotonically without overshoot.
        let mut prev_l = 0.0;
        for _ in 0..64 {
            let (l, r) = filter.process_stereo(1.0, -1.0);
            assert!(l > prev_l && l <= 1.0);
            assert!(approx_eq(l, -r, EPS));
            prev_l = l;
        }
        assert!(prev_l < 1.0); // still smoothing after 64 samples at 500 Hz / 48 kHz

        // Continue until settled close to target.
        for _ in 0..2000 {
            filter.process_stereo(1.0, -1.0);
        }
        let (settled_l, settled_r) = filter.process_stereo(1.0, -1.0);
        assert!(approx_eq(settled_l, 1.0, 1e-3));
        assert!(approx_eq(settled_r, -1.0, 1e-3));

        // Reset clears both channels.
        filter.reset();
        let (after_reset_l, after_reset_r) = filter.process_stereo(0.0, 0.0);
        assert_eq!(after_reset_l, 0.0);
        assert_eq!(after_reset_r, 0.0);

        // Interleaved buffer processing works independently per channel.
        let mut stereo = [1.0, 0.0, 1.0, 0.0];
        let mut lpf = OnePoleLowPass::from_alpha(0.5);
        lpf.process_interleaved_f32(&mut stereo);
        assert!(approx_eq(stereo[0], 0.5, EPS));
        assert!(approx_eq(stereo[1], 0.0, EPS));
        assert!(approx_eq(stereo[2], 0.75, EPS));
        assert!(approx_eq(stereo[3], 0.0, EPS));

        // Occlusion cutoff decreases monotonically with distance.
        let near_fc = OnePoleLowPass::cutoff_for_distance(1.0, 1.0, 50.0);
        let mid_fc = OnePoleLowPass::cutoff_for_distance(25.5, 1.0, 50.0);
        let far_fc = OnePoleLowPass::cutoff_for_distance(50.0, 1.0, 50.0);
        assert!(near_fc > mid_fc && mid_fc > far_fc);
        assert!(approx_eq(far_fc, 600.0, EPS));
    }

    #[test]
    fn voice_lifecycle_and_mix_clamping() {
        let mut mixer = AudioMixer::default();

        let mut loud_a = AudioVoice::new(1, AudioBusId::Sfx);
        loud_a.spatial = false;
        loud_a.gain = 0.8;

        let mut loud_b = AudioVoice::new(2, AudioBusId::Music);
        loud_b.spatial = false;
        loud_b.gain = 0.8;

        let mut quiet_neg = AudioVoice::new(3, AudioBusId::Voice);
        quiet_neg.spatial = false;
        quiet_neg.gain = 2.0;

        mixer.play_voice(loud_a);
        mixer.play_voice(loud_b);
        assert_eq!(mixer.active_voice_count(), 2);

        // Positive sum (1.6) must clamp to +1.0.
        let mut buf = [0.5_f32; 8];
        mixer.mix_interleaved_f32(&mut buf, |_voice, _frame| 1.0);
        assert!(buf.iter().all(|&s| approx_eq(s, 1.0, EPS)));

        // Replace with strongly negative voice; sum must clamp to -1.0.
        assert!(mixer.stop_voice(1));
        assert!(mixer.stop_voice(2));
        assert!(!mixer.stop_voice(999));
        assert_eq!(mixer.active_voice_count(), 0);

        mixer.play_voice(quiet_neg);
        mixer.mix_interleaved_f32(&mut buf, |_voice, _frame| -1.0);
        assert!(buf.iter().all(|&s| approx_eq(s, -1.0, EPS)));

        // Odd-length buffer trailing sample is safely zeroed.
        let mut odd = [0.9_f32; 5];
        mixer.mix_interleaved_f32(&mut odd, |_voice, _frame| 0.25);
        assert!(approx_eq(odd[0], 0.5, EPS));
        assert!(approx_eq(odd[1], 0.5, EPS));
        assert!(approx_eq(odd[2], 0.5, EPS));
        assert!(approx_eq(odd[3], 0.5, EPS));
        assert_eq!(odd[4], 0.0);

        // Non-finite input samples are sanitized to zero.
        mixer.mix_interleaved_f32(&mut buf, |_voice, _frame| f32::NAN);
        assert!(buf.iter().all(|&s| s == 0.0));
    }

    #[test]
    fn default_thread_count_is_positive() {
        assert!(AudioMixer::default_thread_count() >= 1);
    }

    #[test]
    fn parallel_mix_matches_single_threaded_across_buses_and_voices() {
        let mut mixer = AudioMixer::default();
        mixer.set_listener(AudioListener3D::new(
            Vec3::new(1.0, 0.5, 2.0),
            Vec3::new(0.0, 0.0, -1.0),
            Vec3::Y,
        ));
        mixer.set_bus_volume(AudioBusId::Master, 0.9);
        mixer.set_bus_volume(AudioBusId::Sfx, 0.7);
        mixer.set_bus_volume(AudioBusId::Voice, 0.8);
        mixer.set_bus_volume(AudioBusId::Ambient, 0.5);
        mixer.set_bus_volume(AudioBusId::Music, 0.6);
        mixer.set_bus_muted(AudioBusId::Music, true);

        // Non-spatial ambient bed.
        let mut ambient = AudioVoice::new(1, AudioBusId::Ambient);
        ambient.spatial = false;
        ambient.gain = 0.6;
        ambient.pitch = 0.5;
        mixer.play_voice(ambient);

        // Spatial voice hard left on Sfx.
        let mut left_sfx = AudioVoice::new(2, AudioBusId::Sfx);
        left_sfx.position = Vec3::new(-3.0, 0.5, 2.0);
        left_sfx.gain = 0.9;
        left_sfx.min_distance = 2.0;
        left_sfx.max_distance = 30.0;
        left_sfx.pitch = 1.25;
        mixer.play_voice(left_sfx);

        // Spatial voice right-ahead on Voice.
        let mut right_voice = AudioVoice::new(3, AudioBusId::Voice);
        right_voice.position = Vec3::new(4.0, 0.5, -1.0);
        right_voice.gain = 0.8;
        right_voice.min_distance = 1.5;
        right_voice.max_distance = 25.0;
        right_voice.pitch = 0.9;
        mixer.play_voice(right_voice);

        // Voice on muted Music bus (must contribute nothing).
        let mut muted_music = AudioVoice::new(4, AudioBusId::Music);
        muted_music.spatial = false;
        muted_music.gain = 1.0;
        mixer.play_voice(muted_music);

        // Spatial voice beyond max_distance (silent).
        let mut far_sfx = AudioVoice::new(5, AudioBusId::Sfx);
        far_sfx.position = Vec3::new(0.0, 0.0, -200.0);
        far_sfx.min_distance = 1.0;
        far_sfx.max_distance = 50.0;
        mixer.play_voice(far_sfx);

        // Non-playing voice (silent).
        let mut paused = AudioVoice::new(6, AudioBusId::Master);
        paused.spatial = false;
        paused.gain = 1.0;
        mixer.play_voice(paused);
        if let Some(v) = mixer.voice_mut(6) {
            v.playing = false;
        }

        // Additional active voices so 4 worker threads all receive work.
        let mut center_master = AudioVoice::new(7, AudioBusId::Master);
        center_master.position = Vec3::new(1.0, 0.5, -1.5);
        center_master.gain = 0.45;
        center_master.pitch = 1.5;
        mixer.play_voice(center_master);

        let mut right_sfx = AudioVoice::new(8, AudioBusId::Sfx);
        right_sfx.position = Vec3::new(6.0, 0.5, 2.0);
        right_sfx.gain = 0.7;
        right_sfx.min_distance = 2.0;
        right_sfx.max_distance = 40.0;
        right_sfx.pitch = 2.0;
        mixer.play_voice(right_sfx);

        let synth = |voice: &AudioVoice, frame_idx: usize| -> f32 {
            let phase = (frame_idx as f32) * 0.03 * voice.pitch + (voice.id as f32) * 0.7;
            phase.sin() * 0.4 + (phase * 0.5).cos() * 0.1
        };

        let mut single = vec![0.0_f32; 1024];
        let mut parallel = vec![0.0_f32; 1024];
        mixer.mix_interleaved_f32(&mut single, synth);
        mixer.mix_interleaved_f32_parallel(&mut parallel, 4, synth);

        let mut has_nonzero = false;
        let mut has_stereo_diff = false;
        for frame in 0..(single.len() / 2) {
            let l_idx = frame * 2;
            let r_idx = l_idx + 1;
            assert!(
                approx_eq(single[l_idx], parallel[l_idx], 1e-5),
                "left mismatch at frame {frame}: {} vs {}",
                single[l_idx],
                parallel[l_idx]
            );
            assert!(
                approx_eq(single[r_idx], parallel[r_idx], 1e-5),
                "right mismatch at frame {frame}: {} vs {}",
                single[r_idx],
                parallel[r_idx]
            );
            if single[l_idx].abs() > 1e-3 || single[r_idx].abs() > 1e-3 {
                has_nonzero = true;
            }
            if (single[l_idx] - single[r_idx]).abs() > 1e-3 {
                has_stereo_diff = true;
            }
        }
        assert!(has_nonzero);
        assert!(has_stereo_diff);

        // Odd-length buffer >= 512 keeps trailing sample zeroed and matches single-threaded.
        let mut odd_single = vec![0.5_f32; 515];
        let mut odd_parallel = vec![0.5_f32; 515];
        mixer.mix_interleaved_f32(&mut odd_single, synth);
        mixer.mix_interleaved_f32_parallel(&mut odd_parallel, 4, synth);
        for (idx, (&s, &p)) in odd_single.iter().zip(odd_parallel.iter()).enumerate() {
            assert!(
                approx_eq(s, p, 1e-5),
                "odd buffer mismatch at {idx}: {s} vs {p}"
            );
        }
        assert_eq!(odd_parallel[514], 0.0);

        // Small buffer fallback and thread <= 1 fallback.
        let mut small_single = vec![0.0_f32; 128];
        let mut small_parallel = vec![0.0_f32; 128];
        mixer.mix_interleaved_f32(&mut small_single, synth);
        mixer.mix_interleaved_f32_parallel(&mut small_parallel, 4, synth);
        assert_eq!(small_single, small_parallel);

        let mut one_thread = vec![0.0_f32; 1024];
        mixer.mix_interleaved_f32_parallel(&mut one_thread, 1, synth);
        assert_eq!(single, one_thread);

        let mut zero_thread = vec![0.0_f32; 1024];
        mixer.mix_interleaved_f32_parallel(&mut zero_thread, 0, synth);
        assert_eq!(single, zero_thread);

        // Clamping and non-finite sanitization match in parallel mode.
        let mut clamped = vec![0.0_f32; 512];
        mixer.mix_interleaved_f32_parallel(&mut clamped, 4, |_v, _f| 2.0);
        assert!(clamped.iter().all(|&s| (-1.0..=1.0).contains(&s)));

        let mut sanitized = vec![1.0_f32; 512];
        mixer.mix_interleaved_f32_parallel(&mut sanitized, 4, |v, _f| {
            if v.id % 2 == 0 {
                f32::NAN
            } else {
                f32::INFINITY
            }
        });
        assert!(sanitized.iter().all(|&s| s == 0.0));

        // Global mute produces silence.
        mixer.set_muted(true);
        let mut muted_out = vec![0.5_f32; 512];
        mixer.mix_interleaved_f32_parallel(&mut muted_out, 4, synth);
        assert!(muted_out.iter().all(|&s| s == 0.0));
    }
}
