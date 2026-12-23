//! Multi-bus software audio mixer with stereo panning, distance attenuation,
//! reverb wet send, and soft limiting.

use crate::environment::EnvironmentFrame;
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::f32::consts::FRAC_PI_4;

/// Logical mixer buses routed into [`AudioBus::Master`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum AudioBus {
    /// Final output bus summing all child buses before soft limiting.
    Master = 0,
    /// Sound effects bus.
    Sfx = 1,
    /// Background music bus.
    Music = 2,
    /// User interface feedback bus.
    Ui = 3,
}

impl AudioBus {
    /// Number of mixer buses.
    pub const COUNT: usize = 4;

    /// All mixer buses in canonical index order.
    pub const ALL: [Self; Self::COUNT] = [Self::Master, Self::Sfx, Self::Music, Self::Ui];

    /// Array index corresponding to this bus.
    #[inline]
    pub const fn index(self) -> usize {
        self as usize
    }
}

/// Configuration and live peak meters for a single audio bus.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BusState {
    /// Linear gain multiplier (`1.0` = unity, clamped to `[0.0, 4.0]`).
    pub gain: f32,
    /// Whether this bus is muted.
    pub muted: bool,
    /// Whether this bus is soloed (child buses only).
    pub solo: bool,
    /// Wet send amount routed into the global stereo reverb (`[0.0, 1.0]`).
    pub reverb_send: f32,
    /// Peak absolute left amplitude observed in the most recent render pass.
    pub peak_left: f32,
    /// Peak absolute right amplitude observed in the most recent render pass.
    pub peak_right: f32,
}

impl Default for BusState {
    fn default() -> Self {
        Self {
            gain: 1.0,
            muted: false,
            solo: false,
            reverb_send: 0.0,
            peak_left: 0.0,
            peak_right: 0.0,
        }
    }
}

impl BusState {
    /// Creates a new bus state with the given linear gain and reverb send.
    pub fn new(gain: f32, reverb_send: f32) -> Self {
        Self {
            gain: gain.clamp(0.0, 4.0),
            reverb_send: reverb_send.clamp(0.0, 1.0),
            ..Self::default()
        }
    }

    /// Resets peak meters to zero.
    #[inline]
    pub fn reset_meters(&mut self) {
        self.peak_left = 0.0;
        self.peak_right = 0.0;
    }

    #[inline]
    fn record_peak(&mut self, left: f32, right: f32) {
        let l = left.abs();
        let r = right.abs();
        if l > self.peak_left {
            self.peak_left = l;
        }
        if r > self.peak_right {
            self.peak_right = r;
        }
    }
}

/// Listener position and right axis used for 3D stereo panning and attenuation.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MixerListener {
    /// World-space listener position.
    pub position: Vec3,
    /// Normalized world-space right vector (positive X in listener space).
    pub right: Vec3,
}

impl Default for MixerListener {
    fn default() -> Self {
        Self {
            position: Vec3::ZERO,
            right: Vec3::X,
        }
    }
}

impl MixerListener {
    /// Constructs a listener, normalizing `right` (falling back to [`Vec3::X`]).
    pub fn new(position: Vec3, right: Vec3) -> Self {
        Self {
            position,
            right: right.normalize_or(Vec3::X),
        }
    }
}

/// Distance attenuation curve model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum AttenuationCurve {
    /// Linear ramp from `1.0` at `min_distance` to `0.0` at `max_distance`.
    #[default]
    Linear,
    /// Smooth cubic Hermite falloff from `min_distance` to `max_distance`.
    Smoothstep,
    /// Clamped inverse-distance falloff scaled by `rolloff`.
    Inverse,
    /// Exponential power falloff `((1.0 - t).powf(rolloff))`.
    Exponential,
}

/// Parameters controlling distance-based gain attenuation.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AttenuationParams {
    /// Attenuation curve shape.
    pub curve: AttenuationCurve,
    /// Distance within which the source plays at full gain (`1.0`).
    pub min_distance: f32,
    /// Distance at which the source reaches silence (`0.0`).
    pub max_distance: f32,
    /// Curve rolloff factor (positive; higher values drop off faster).
    pub rolloff: f32,
}

impl Default for AttenuationParams {
    fn default() -> Self {
        Self {
            curve: AttenuationCurve::Linear,
            min_distance: 1.0,
            max_distance: 50.0,
            rolloff: 1.0,
        }
    }
}

/// Computes normalized distance attenuation in `[0.0, 1.0]`.
pub fn compute_distance_attenuation(distance: f32, params: &AttenuationParams) -> f32 {
    if !distance.is_finite() {
        return 0.0;
    }
    let min_d = params.min_distance.max(0.0);
    let max_d = params.max_distance.max(min_d);
    let rolloff = params.rolloff.max(0.01);

    if distance <= min_d {
        return 1.0;
    }
    if max_d <= min_d || distance >= max_d {
        return 0.0;
    }

    let span = max_d - min_d;
    let t = ((distance - min_d) / span).clamp(0.0, 1.0);

    match params.curve {
        AttenuationCurve::Linear => 1.0 - t,
        AttenuationCurve::Smoothstep => {
            let s = 1.0 - t;
            s * s * (3.0 - 2.0 * s)
        }
        AttenuationCurve::Inverse => {
            let ref_d = min_d.max(0.001);
            let denom = ref_d + rolloff * (distance - ref_d);
            let raw = (ref_d / denom).clamp(0.0, 1.0);
            // Taper smoothly to zero at max_distance so there is no step cutoff.
            raw * (1.0 - t)
        }
        AttenuationCurve::Exponential => (1.0 - t).powf(rolloff),
    }
}

/// Computes stereo pan in `[-1.0, 1.0]` from listener orientation and source position.
///
/// Returns `-1.0` for hard left, `0.0` for center, and `1.0` for hard right.
pub fn compute_stereo_pan(listener: &MixerListener, source_position: Vec3) -> f32 {
    let delta = source_position - listener.position;
    let dist_sq = delta.length_squared();
    if dist_sq <= 1e-8 || !dist_sq.is_finite() {
        return 0.0;
    }
    let dir = delta / dist_sq.sqrt();
    let right = listener.right.normalize_or(Vec3::X);
    dir.dot(right).clamp(-1.0, 1.0)
}

/// Computes constant-power stereo panning gains `(left, right)` for `pan` in `[-1.0, 1.0]`.
#[inline]
pub fn constant_power_pan(pan: f32) -> (f32, f32) {
    let clamped = pan.clamp(-1.0, 1.0);
    let angle = (clamped + 1.0) * FRAC_PI_4;
    (angle.cos(), angle.sin())
}

/// Parameters describing the stereo feedback-comb reverb send processor.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ReverbParams {
    /// Delay feedback amount controlling perceived room size (`[0.0, 0.98]`).
    pub room_size: f32,
    /// High-frequency damping applied inside comb feedback loops (`[0.0, 0.98]`).
    pub damping: f32,
    /// Wet signal mix multiplier (`[0.0, 1.0]`).
    pub wet_level: f32,
    /// Stereo spread offset in samples applied to right-channel delay lines.
    pub stereo_spread: usize,
}

impl Default for ReverbParams {
    fn default() -> Self {
        Self {
            room_size: 0.55,
            damping: 0.4,
            wet_level: 0.35,
            stereo_spread: 23,
        }
    }
}

#[derive(Debug, Clone)]
struct CombFilter {
    buffer: Vec<f32>,
    index: usize,
    filter_store: f32,
}

impl CombFilter {
    fn new(delay_samples: usize) -> Self {
        Self {
            buffer: vec![0.0; delay_samples.max(1)],
            index: 0,
            filter_store: 0.0,
        }
    }

    #[inline]
    fn process(&mut self, input: f32, feedback: f32, damp: f32) -> f32 {
        let output = self.buffer[self.index];
        self.filter_store = output * (1.0 - damp) + self.filter_store * damp;
        let written = input + self.filter_store * feedback;
        self.buffer[self.index] = if written.is_finite() { written } else { 0.0 };
        self.index += 1;
        if self.index >= self.buffer.len() {
            self.index = 0;
        }
        output
    }

    fn reset(&mut self) {
        self.buffer.fill(0.0);
        self.index = 0;
        self.filter_store = 0.0;
    }
}

#[derive(Debug, Clone)]
struct AllpassFilter {
    buffer: Vec<f32>,
    index: usize,
}

impl AllpassFilter {
    fn new(delay_samples: usize) -> Self {
        Self {
            buffer: vec![0.0; delay_samples.max(1)],
            index: 0,
        }
    }

    #[inline]
    fn process(&mut self, input: f32) -> f32 {
        const FEEDBACK: f32 = 0.5;
        let buffered = self.buffer[self.index];
        let output = -input + buffered;
        let written = input + buffered * FEEDBACK;
        self.buffer[self.index] = if written.is_finite() { written } else { 0.0 };
        self.index += 1;
        if self.index >= self.buffer.len() {
            self.index = 0;
        }
        output
    }

    fn reset(&mut self) {
        self.buffer.fill(0.0);
        self.index = 0;
    }
}

/// Lightweight Schroeder-style stereo reverb used as a shared wet send bus.
#[derive(Debug, Clone)]
pub struct StereoReverb {
    params: ReverbParams,
    combs_l: Vec<CombFilter>,
    combs_r: Vec<CombFilter>,
    allpass_l: Vec<AllpassFilter>,
    allpass_r: Vec<AllpassFilter>,
}

impl StereoReverb {
    // Classic Freeverb delay lengths tuned for 44.1 kHz.
    const COMB_DELAYS_44K: [usize; 4] = [1116, 1277, 1422, 1617];
    const ALLPASS_DELAYS_44K: [usize; 2] = [556, 441];

    /// Constructs a new stereo reverb scaled to `sample_rate`.
    pub fn new(sample_rate: u32, params: ReverbParams) -> Self {
        let sr = sample_rate.max(8_000) as f32;
        let scale = sr / 44_100.0;
        let spread = params.stereo_spread;

        let combs_l = Self::COMB_DELAYS_44K
            .iter()
            .map(|&d| CombFilter::new(((d as f32) * scale).round() as usize))
            .collect();
        let combs_r = Self::COMB_DELAYS_44K
            .iter()
            .map(|&d| CombFilter::new(((d as f32) * scale).round() as usize + spread))
            .collect();
        let allpass_l = Self::ALLPASS_DELAYS_44K
            .iter()
            .map(|&d| AllpassFilter::new(((d as f32) * scale).round() as usize))
            .collect();
        let allpass_r = Self::ALLPASS_DELAYS_44K
            .iter()
            .map(|&d| AllpassFilter::new(((d as f32) * scale).round() as usize + spread))
            .collect();

        Self {
            params,
            combs_l,
            combs_r,
            allpass_l,
            allpass_r,
        }
    }

    /// Returns the current reverb parameters.
    pub fn params(&self) -> ReverbParams {
        self.params
    }

    /// Updates reverb parameters without reallocating delay buffers.
    pub fn set_params(&mut self, params: ReverbParams) {
        self.params = ReverbParams {
            room_size: params.room_size.clamp(0.0, 0.98),
            damping: params.damping.clamp(0.0, 0.98),
            wet_level: params.wet_level.clamp(0.0, 1.0),
            stereo_spread: self.params.stereo_spread,
        };
    }

    /// Processes a single stereo wet-send frame and returns the wet output `(left, right)`.
    #[inline]
    pub fn process_frame(&mut self, in_l: f32, in_r: f32) -> (f32, f32) {
        let mono_in = (in_l + in_r) * 0.15;
        let feedback = self.params.room_size.clamp(0.0, 0.98);
        let damp = self.params.damping.clamp(0.0, 0.98);

        let mut out_l = 0.0;
        let mut out_r = 0.0;
        for comb in &mut self.combs_l {
            out_l += comb.process(mono_in, feedback, damp);
        }
        for comb in &mut self.combs_r {
            out_r += comb.process(mono_in, feedback, damp);
        }
        for ap in &mut self.allpass_l {
            out_l = ap.process(out_l);
        }
        for ap in &mut self.allpass_r {
            out_r = ap.process(out_r);
        }

        let wet = self.params.wet_level.clamp(0.0, 1.0);
        (out_l * wet, out_r * wet)
    }

    /// Clears all internal delay lines.
    pub fn reset(&mut self) {
        for c in &mut self.combs_l {
            c.reset();
        }
        for c in &mut self.combs_r {
            c.reset();
        }
        for a in &mut self.allpass_l {
            a.reset();
        }
        for a in &mut self.allpass_r {
            a.reset();
        }
    }
}

/// Parameters for the master bus soft limiter.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SoftLimiterParams {
    /// Amplitude threshold above which soft limiting begins (`[0.1, 1.0]`).
    pub threshold: f32,
    /// Absolute maximum output ceiling (`[0.1, 1.0]`, should be `>= threshold`).
    pub ceiling: f32,
    /// Envelope attack time in milliseconds.
    pub attack_ms: f32,
    /// Envelope release time in milliseconds.
    pub release_ms: f32,
}

impl Default for SoftLimiterParams {
    fn default() -> Self {
        Self {
            threshold: 0.85,
            ceiling: 0.98,
            attack_ms: 2.0,
            release_ms: 80.0,
        }
    }
}

/// Peak-following soft limiter with smooth `tanh` ceiling saturation.
#[derive(Debug, Clone)]
pub struct SoftLimiter {
    params: SoftLimiterParams,
    attack_coeff: f32,
    release_coeff: f32,
    envelope: f32,
    last_gain: f32,
}

impl SoftLimiter {
    /// Constructs a new soft limiter tuned for `sample_rate`.
    pub fn new(sample_rate: u32, params: SoftLimiterParams) -> Self {
        let mut limiter = Self {
            params: SoftLimiterParams::default(),
            attack_coeff: 0.0,
            release_coeff: 0.0,
            envelope: 0.0,
            last_gain: 1.0,
        };
        limiter.configure(sample_rate, params);
        limiter
    }

    /// Updates limiter parameters and envelope coefficients.
    pub fn configure(&mut self, sample_rate: u32, params: SoftLimiterParams) {
        let sr = sample_rate.max(8_000) as f32;
        let threshold = params.threshold.clamp(0.1, 1.0);
        let ceiling = params.ceiling.clamp(threshold, 1.0);
        let attack_ms = params.attack_ms.max(0.1);
        let release_ms = params.release_ms.max(1.0);

        self.params = SoftLimiterParams {
            threshold,
            ceiling,
            attack_ms,
            release_ms,
        };
        self.attack_coeff = (-1.0 / (0.001 * attack_ms * sr)).exp();
        self.release_coeff = (-1.0 / (0.001 * release_ms * sr)).exp();
    }

    /// Returns the active limiter parameters.
    pub fn params(&self) -> SoftLimiterParams {
        self.params
    }

    /// Returns the linear gain applied to the most recent frame (`<= 1.0`).
    #[inline]
    pub fn last_gain(&self) -> f32 {
        self.last_gain
    }

    /// Processes a single stereo frame, keeping output safely within `[-ceiling, ceiling]`.
    #[inline]
    pub fn process_frame(&mut self, left: f32, right: f32) -> (f32, f32) {
        let in_l = if left.is_finite() { left } else { 0.0 };
        let in_r = if right.is_finite() { right } else { 0.0 };
        let peak = in_l.abs().max(in_r.abs());

        let coeff = if peak > self.envelope {
            self.attack_coeff
        } else {
            self.release_coeff
        };
        self.envelope = peak + coeff * (self.envelope - peak);

        let gain = if self.envelope > self.params.threshold {
            self.params.threshold / self.envelope
        } else {
            1.0
        };
        self.last_gain = gain;

        (self.soft_clip(in_l * gain), self.soft_clip(in_r * gain))
    }

    /// Processes an interleaved stereo frame buffer in place.
    pub fn process_buffer(&mut self, buffer: &mut [[f32; 2]]) {
        for frame in buffer {
            let (l, r) = self.process_frame(frame[0], frame[1]);
            frame[0] = l;
            frame[1] = r;
        }
    }

    /// Resets the envelope follower state.
    pub fn reset(&mut self) {
        self.envelope = 0.0;
        self.last_gain = 1.0;
    }

    #[inline]
    fn soft_clip(&self, sample: f32) -> f32 {
        let ceil = self.params.ceiling;
        let knee = self.params.threshold;
        let abs = sample.abs();
        if abs <= knee {
            return sample;
        }
        let headroom = (ceil - knee).max(1e-4);
        let over = (abs - knee) / headroom;
        let shaped = knee + headroom * over.tanh();
        sample.signum() * shaped.min(ceil)
    }
}

/// Parameters for spawning a voice on [`AudioMixer`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct VoiceParams {
    /// Target mixer bus (values equal to [`AudioBus::Master`] route to [`AudioBus::Sfx`]).
    pub bus: AudioBus,
    /// Linear voice gain multiplier.
    pub gain: f32,
    /// Static stereo pan in `[-1.0, 1.0]` (overridden when `position` is `Some`).
    pub pan: f32,
    /// Per-voice reverb send level in `[0.0, 1.0]`.
    pub reverb_send: f32,
    /// Whether playback loops from the beginning when reaching the end of `samples`.
    pub looping: bool,
    /// Optional world-space position enabling distance attenuation and dynamic panning.
    pub position: Option<Vec3>,
    /// Distance attenuation model used when `position` is `Some`.
    pub attenuation: AttenuationParams,
}

impl Default for VoiceParams {
    fn default() -> Self {
        Self {
            bus: AudioBus::Sfx,
            gain: 1.0,
            pan: 0.0,
            reverb_send: 0.0,
            looping: false,
            position: None,
            attenuation: AttenuationParams::default(),
        }
    }
}

#[derive(Debug, Clone)]
struct MixerVoice {
    id: u64,
    params: VoiceParams,
    samples: Vec<f32>,
    cursor: usize,
    finished: bool,
    channel_gain: [f32; 2],
    path: PathFilter,
}

#[derive(Debug, Clone)]
struct PathFilter {
    sample: f32,
    gain: f32,
    coef: f32,
    target_gain: f32,
    target_coef: f32,
}
impl Default for PathFilter {
    fn default() -> Self {
        Self {
            sample: 0.0,
            gain: 1.0,
            coef: 1.0,
            target_gain: 1.0,
            target_coef: 1.0,
        }
    }
}
impl PathFilter {
    fn reset_target(&mut self) {
        self.target_gain = 1.0;
        self.target_coef = 1.0;
    }
    fn filter(&mut self, input: f32, step: f32) -> f32 {
        if self.target_gain == 1.0 && self.gain > 0.99999 && self.coef > 0.99999 {
            self.gain = 1.0;
            self.coef = 1.0;
            self.sample = input;
            return input;
        }
        self.gain += (self.target_gain - self.gain) * step;
        self.coef += (self.target_coef - self.coef) * step;
        self.sample += (input - self.sample) * self.coef;
        self.sample * self.gain
    }
}

// A separate environmental return: transitioning rooms never changes manual mixer presets or UI.
#[derive(Debug, Clone)]
struct RoomBus {
    reverb: StereoReverb,
    wet: f32,
    dry: f32,
    target_wet: f32,
    target_dry: f32,
    feedback: f32,
    target_feedback: f32,
    target_damping: f32,
    tail_left: u32,
    decay_frames: u32,
}
impl RoomBus {
    fn new(sr: u32) -> Self {
        Self {
            reverb: StereoReverb::new(
                sr,
                ReverbParams {
                    wet_level: 1.0,
                    ..Default::default()
                },
            ),
            wet: 0.0,
            dry: 1.0,
            target_wet: 0.0,
            target_dry: 1.0,
            feedback: 0.0,
            target_feedback: 0.0,
            target_damping: 0.35,
            tail_left: 0,
            decay_frames: sr,
        }
    }
    fn set(&mut self, p: crate::acoustics::ReverbParams, sr: u32) {
        let finite =
            |v: f32, def: f32, lo: f32, hi: f32| if v.is_finite() { v.clamp(lo, hi) } else { def };
        self.target_wet = finite(p.wet_mix, 0.0, 0.0, 1.0);
        self.target_dry = finite(p.dry_mix, 1.0, 0.0, 1.0);
        let rt = finite(p.decay_sec, 0.0, 0.0, 12.0);
        // Keep the final room's tail when stepping outside; only the new send fades.
        if self.target_wet > 0.0 {
            self.target_feedback = if rt > 0.0 {
                10.0_f32.powf(-3.0 * 0.031 / rt).min(0.98)
            } else {
                0.0
            };
            self.target_damping = 0.20 + 0.52 * finite(p.room_size, 0.0, 0.0, 1.0);
            self.decay_frames = ((rt + 0.28) * sr as f32) as u32;
        }
    }
    fn step(&mut self, s: f32) {
        self.wet += (self.target_wet - self.wet) * s;
        self.dry += (self.target_dry - self.dry) * s;
        self.feedback += (self.target_feedback - self.feedback) * s;
        if self.target_wet == 0.0 && self.wet < 1e-5 {
            self.wet = 0.0;
        }
    }
    fn process(&mut self, l: f32, r: f32) -> (f32, f32) {
        if l.abs() + r.abs() > 1e-10 {
            self.tail_left = self.decay_frames;
        } else if self.tail_left == 0 {
            return (0.0, 0.0);
        } else {
            self.tail_left -= 1;
            if self.tail_left == 0 {
                self.reverb.reset();
                return (0.0, 0.0);
            }
        }
        let wet = &mut self.reverb;
        wet.params.room_size = self.feedback;
        wet.params.damping = self.target_damping;
        wet.process_frame(l, r)
    }
}

/// Serializable mixer snapshot for saving/restoring mixer presets.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioMixerConfig {
    /// Output sample rate in Hz.
    pub sample_rate: u32,
    /// State for each bus ordered by [`AudioBus::ALL`].
    pub buses: [BusState; AudioBus::COUNT],
    /// Global reverb send parameters.
    pub reverb: ReverbParams,
    /// Master soft limiter parameters.
    pub limiter: SoftLimiterParams,
}

impl Default for AudioMixerConfig {
    fn default() -> Self {
        Self {
            sample_rate: 48_000,
            buses: [BusState::default(); AudioBus::COUNT],
            reverb: ReverbParams::default(),
            limiter: SoftLimiterParams::default(),
        }
    }
}

/// Multi-bus software audio mixer supporting stereo panning, distance attenuation,
/// shared stereo reverb wet send, and master soft limiting.
#[derive(Debug, Clone)]
pub struct AudioMixer {
    sample_rate: u32,
    buses: [BusState; AudioBus::COUNT],
    listener: MixerListener,
    reverb: StereoReverb,
    limiter: SoftLimiter,
    voices: Vec<MixerVoice>,
    next_voice_id: u64,
    room: Option<RoomBus>,
    transition_step: f32,
}

impl AudioMixer {
    /// Creates a new audio mixer at the specified sample rate (clamped to `>= 8000` Hz).
    pub fn new(sample_rate: u32) -> Self {
        let sr = sample_rate.max(8_000);
        Self {
            sample_rate: sr,
            buses: [BusState::default(); AudioBus::COUNT],
            listener: MixerListener::default(),
            reverb: StereoReverb::new(sr, ReverbParams::default()),
            limiter: SoftLimiter::new(sr, SoftLimiterParams::default()),
            voices: Vec::new(),
            next_voice_id: 1,
            room: None,
            transition_step: 1.0 - (-1.0 / (0.040 * sr as f32)).exp(),
        }
    }

    /// Builds a mixer from a serialized [`AudioMixerConfig`].
    pub fn from_config(config: &AudioMixerConfig) -> Self {
        let sr = config.sample_rate.max(8_000);
        Self {
            sample_rate: sr,
            buses: config.buses,
            listener: MixerListener::default(),
            reverb: StereoReverb::new(sr, config.reverb),
            limiter: SoftLimiter::new(sr, config.limiter),
            voices: Vec::new(),
            next_voice_id: 1,
            room: None,
            transition_step: 1.0 - (-1.0 / (0.040 * sr as f32)).exp(),
        }
    }

    /// Exports the mixer's current configuration as a serializable [`AudioMixerConfig`].
    pub fn to_config(&self) -> AudioMixerConfig {
        AudioMixerConfig {
            sample_rate: self.sample_rate,
            buses: self.buses,
            reverb: self.reverb.params(),
            limiter: self.limiter.params(),
        }
    }

    /// Returns the mixer sample rate in Hz.
    #[inline]
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Returns an immutable reference to the given bus state.
    #[inline]
    pub fn bus(&self, bus: AudioBus) -> &BusState {
        &self.buses[bus.index()]
    }

    /// Returns a mutable reference to the given bus state.
    #[inline]
    pub fn bus_mut(&mut self, bus: AudioBus) -> &mut BusState {
        &mut self.buses[bus.index()]
    }

    /// Sets the linear gain for `bus` (clamped to `[0.0, 4.0]`).
    pub fn set_bus_gain(&mut self, bus: AudioBus, gain: f32) {
        self.buses[bus.index()].gain = gain.clamp(0.0, 4.0);
    }

    /// Mutes or unmutes `bus`.
    pub fn set_bus_muted(&mut self, bus: AudioBus, muted: bool) {
        self.buses[bus.index()].muted = muted;
    }

    /// Sets solo state for `bus`.
    pub fn set_bus_solo(&mut self, bus: AudioBus, solo: bool) {
        self.buses[bus.index()].solo = solo;
    }

    /// Sets the reverb wet send level for `bus` (clamped to `[0.0, 1.0]`).
    pub fn set_bus_reverb_send(&mut self, bus: AudioBus, send: f32) {
        self.buses[bus.index()].reverb_send = send.clamp(0.0, 1.0);
    }

    /// Updates the 3D listener used for spatial voice panning and attenuation.
    pub fn set_listener(&mut self, listener: MixerListener) {
        self.listener = MixerListener::new(listener.position, listener.right);
    }

    /// Returns the current 3D listener.
    pub fn listener(&self) -> MixerListener {
        self.listener
    }

    /// Updates the global reverb parameters.
    pub fn set_reverb_params(&mut self, params: ReverbParams) {
        self.reverb.set_params(params);
    }

    /// Returns the active reverb parameters.
    pub fn reverb_params(&self) -> ReverbParams {
        self.reverb.params()
    }

    /// Updates the master soft limiter parameters.
    pub fn set_limiter_params(&mut self, params: SoftLimiterParams) {
        self.limiter.configure(self.sample_rate, params);
    }

    /// Returns the active soft limiter parameters.
    pub fn limiter_params(&self) -> SoftLimiterParams {
        self.limiter.params()
    }

    /// Spawns a mono PCM voice on the mixer and returns its unique voice ID.
    pub fn play_voice(&mut self, samples: Vec<f32>, mut params: VoiceParams) -> u64 {
        let id = self.next_voice_id;
        self.next_voice_id += 1;

        if params.bus == AudioBus::Master {
            params.bus = AudioBus::Sfx;
        }
        params.gain = params.gain.clamp(0.0, 4.0);
        params.pan = params.pan.clamp(-1.0, 1.0);
        params.reverb_send = params.reverb_send.clamp(0.0, 1.0);

        let finished = samples.is_empty();
        self.voices.push(MixerVoice {
            id,
            params,
            samples,
            cursor: 0,
            finished,
            channel_gain: [1.0; 2],
            path: PathFilter::default(),
        });
        id
    }

    /// Apply a low-rate game-thread probe. Only positioned SFX enter the environment path;
    /// music, UI, non-spatial voices and existing manually authored sends stay independent.
    pub fn apply_environment(&mut self, frame: &EnvironmentFrame) {
        let sr = self.sample_rate;
        let room = self.room.get_or_insert_with(|| RoomBus::new(sr));
        room.set(frame.room, sr);
        for v in &mut self.voices {
            v.path.reset_target();
            if v.params.position.is_none() || v.params.bus != AudioBus::Sfx {
                continue;
            }
            if let Some(p) = frame.path(v.id) {
                let amount = p.obstruction.clamp(0.0, 1.0);
                if amount > 0.0 {
                    let hz = if p.cutoff_hz.is_finite() {
                        p.cutoff_hz.clamp(20.0, sr as f32 * 0.48)
                    } else {
                        sr as f32 * 0.48
                    };
                    v.path.target_coef = 1.0 - (-std::f32::consts::TAU * hz / sr as f32).exp();
                    v.path.target_gain = 1.0 - 0.72 * amount;
                }
            }
        }
    }

    /// Discard this session's tails and filters, without touching music, bus levels or the listener.
    pub fn clear_environment(&mut self) {
        self.room = None;
        for v in &mut self.voices {
            v.path = PathFilter::default();
        }
    }

    /// Updates the world position of an active voice.
    pub fn set_voice_position(&mut self, id: u64, position: Option<Vec3>) -> bool {
        if let Some(voice) = self.voices.iter_mut().find(|v| v.id == id) {
            voice.params.position = position;
            return true;
        }
        false
    }

    /// Stops and removes a voice by ID. Returns `true` if a voice was removed.
    pub fn stop_voice(&mut self, id: u64) -> bool {
        let before = self.voices.len();
        self.voices.retain(|v| v.id != id);
        self.voices.len() != before
    }

    /// Removes all active voices.
    pub fn stop_all_voices(&mut self) {
        self.voices.clear();
        self.clear_environment();
    }

    /// Returns the number of currently active voices.
    pub fn active_voice_count(&self) -> usize {
        self.voices.len()
    }

    /// Resets peak meters across all buses.
    pub fn reset_meters(&mut self) {
        for bus in &mut self.buses {
            bus.reset_meters();
        }
    }

    /// Renders stereo frames into `out`, applying spatialization, bus mixing,
    /// reverb wet send, master bus control, and soft limiting.
    pub fn render_frames(&mut self, out: &mut [[f32; 2]]) {
        self.reset_meters();

        let any_solo = AudioBus::ALL
            .iter()
            .skip(1)
            .any(|&b| self.buses[b.index()].solo);

        let mut bus_audible = [false; AudioBus::COUNT];
        for bus in AudioBus::ALL.iter().skip(1) {
            let state = &self.buses[bus.index()];
            bus_audible[bus.index()] = !state.muted && (!any_solo || state.solo);
        }

        let master_muted = self.buses[AudioBus::Master.index()].muted;
        let master_gain = self.buses[AudioBus::Master.index()].gain;
        let master_reverb_send = self.buses[AudioBus::Master.index()].reverb_send;

        // Listener and voice transforms are immutable for this callback. Cache expensive
        // spatial math once per block rather than once per voice per sample.
        for voice in &mut self.voices {
            let (att, pan) = if let Some(pos) = voice.params.position {
                (
                    compute_distance_attenuation(
                        (pos - self.listener.position).length(),
                        &voice.params.attenuation,
                    ),
                    compute_stereo_pan(&self.listener, pos),
                )
            } else {
                (1.0, voice.params.pan)
            };
            let (l, r) = constant_power_pan(pan);
            let g = voice.params.gain * att;
            voice.channel_gain = [l * g, r * g];
        }
        for frame in out.iter_mut() {
            let (mut env_l, mut env_r) = (0.0f32, 0.0f32);
            let (env_send, env_dry) = if let Some(room) = &mut self.room {
                room.step(self.transition_step);
                (room.wet, room.dry)
            } else {
                (0.0, 1.0)
            };
            let mut bus_sums = [[0.0_f32; 2]; AudioBus::COUNT];

            for voice in &mut self.voices {
                if voice.finished {
                    continue;
                }
                let sample = voice.samples[voice.cursor];
                voice.cursor += 1;
                if voice.cursor >= voice.samples.len() {
                    if voice.params.looping && !voice.samples.is_empty() {
                        voice.cursor = 0;
                    } else {
                        voice.finished = true;
                    }
                }

                let bus_idx = voice.params.bus.index();
                if !bus_audible[bus_idx] {
                    continue;
                }

                let spatial = voice.params.bus == AudioBus::Sfx
                    && voice.params.position.is_some()
                    && self.room.is_some();
                let input = if spatial {
                    voice.path.filter(sample, self.transition_step)
                } else {
                    sample
                };
                let left = input * voice.channel_gain[0];
                let right = input * voice.channel_gain[1];
                let dry = if spatial { env_dry } else { 1.0 };
                bus_sums[bus_idx][0] += left * dry;
                bus_sums[bus_idx][1] += right * dry;
                if spatial {
                    env_l += left * env_send;
                    env_r += right * env_send;
                }

                if voice.params.reverb_send > 0.0 {
                    bus_sums[AudioBus::Master.index()][0] += left * voice.params.reverb_send;
                    bus_sums[AudioBus::Master.index()][1] += right * voice.params.reverb_send;
                }
            }

            let mut dry_l = 0.0_f32;
            let mut dry_r = 0.0_f32;
            let mut wet_in_l = bus_sums[AudioBus::Master.index()][0];
            let mut wet_in_r = bus_sums[AudioBus::Master.index()][1];

            for bus in AudioBus::ALL.iter().skip(1) {
                let idx = bus.index();
                let state = &mut self.buses[idx];
                if !bus_audible[idx] {
                    continue;
                }
                let bl = bus_sums[idx][0] * state.gain;
                let br = bus_sums[idx][1] * state.gain;
                state.record_peak(bl, br);
                dry_l += bl;
                dry_r += br;

                if state.reverb_send > 0.0 {
                    wet_in_l += bl * state.reverb_send;
                    wet_in_r += br * state.reverb_send;
                }
            }

            if master_reverb_send > 0.0 {
                wet_in_l += dry_l * master_reverb_send;
                wet_in_r += dry_r * master_reverb_send;
            }

            let (mut wet_l, mut wet_r) = self.reverb.process_frame(wet_in_l, wet_in_r);
            if let Some(room) = &mut self.room {
                let (l, r) = room.process(env_l, env_r);
                // Old environmental tails also honor SFX mute and solo routing.
                if bus_audible[AudioBus::Sfx.index()] {
                    wet_l += l * self.buses[AudioBus::Sfx.index()].gain;
                    wet_r += r * self.buses[AudioBus::Sfx.index()].gain;
                }
            }

            let (pre_l, pre_r) = if master_muted {
                (0.0, 0.0)
            } else {
                ((dry_l + wet_l) * master_gain, (dry_r + wet_r) * master_gain)
            };

            let (lim_l, lim_r) = self.limiter.process_frame(pre_l, pre_r);
            self.buses[AudioBus::Master.index()].record_peak(lim_l, lim_r);
            *frame = [lim_l, lim_r];
        }

        self.voices.retain(|v| !v.finished);
    }

    /// Convenience wrapper rendering interleaved `[L, R, L, R, ...]` samples.
    pub fn render_interleaved(&mut self, out: &mut [f32]) {
        let frame_count = out.len() / 2;
        let mut frames = vec![[0.0_f32; 2]; frame_count];
        self.render_frames(&mut frames);
        for (i, frame) in frames.iter().enumerate() {
            out[i * 2] = frame[0];
            out[i * 2 + 1] = frame[1];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx_eq(a: f32, b: f32, eps: f32) -> bool {
        (a - b).abs() <= eps
    }

    #[test]
    fn constant_power_pan_center_left_right() {
        let (cl, cr) = constant_power_pan(0.0);
        assert!(approx_eq(cl, cr, 1e-5));
        assert!(approx_eq(cl * cl + cr * cr, 1.0, 1e-5));

        let (ll, lr) = constant_power_pan(-1.0);
        assert!(approx_eq(ll, 1.0, 1e-5));
        assert!(approx_eq(lr, 0.0, 1e-5));

        let (rl, rr) = constant_power_pan(1.0);
        assert!(approx_eq(rl, 0.0, 1e-5));
        assert!(approx_eq(rr, 1.0, 1e-5));
    }

    #[test]
    fn distance_attenuation_curves() {
        let mut params = AttenuationParams {
            curve: AttenuationCurve::Linear,
            min_distance: 2.0,
            max_distance: 10.0,
            rolloff: 2.0,
        };
        assert_eq!(compute_distance_attenuation(1.0, &params), 1.0);
        assert_eq!(compute_distance_attenuation(10.0, &params), 0.0);
        assert_eq!(compute_distance_attenuation(20.0, &params), 0.0);
        assert!(approx_eq(
            compute_distance_attenuation(6.0, &params),
            0.5,
            1e-5
        ));

        params.curve = AttenuationCurve::Smoothstep;
        assert!(approx_eq(
            compute_distance_attenuation(6.0, &params),
            0.5,
            1e-5
        ));
        assert!(compute_distance_attenuation(4.0, &params) > 0.5);

        params.curve = AttenuationCurve::Exponential;
        assert!(approx_eq(
            compute_distance_attenuation(6.0, &params),
            0.25,
            1e-5
        ));

        params.curve = AttenuationCurve::Inverse;
        let inv_mid = compute_distance_attenuation(6.0, &params);
        assert!(inv_mid > 0.0 && inv_mid < 0.5);
    }

    #[test]
    fn distance_attenuation_handles_degenerate_and_nan() {
        let params = AttenuationParams {
            curve: AttenuationCurve::Linear,
            min_distance: 5.0,
            max_distance: 5.0,
            rolloff: 1.0,
        };
        assert_eq!(compute_distance_attenuation(4.0, &params), 1.0);
        assert_eq!(compute_distance_attenuation(5.0, &params), 1.0);
        assert_eq!(compute_distance_attenuation(5.1, &params), 0.0);
        assert_eq!(compute_distance_attenuation(f32::NAN, &params), 0.0);
        assert_eq!(compute_distance_attenuation(f32::INFINITY, &params), 0.0);
    }

    #[test]
    fn stereo_pan_from_listener() {
        let listener = MixerListener::new(Vec3::ZERO, Vec3::X);
        assert!(approx_eq(
            compute_stereo_pan(&listener, Vec3::ZERO),
            0.0,
            1e-5
        ));
        assert!(approx_eq(
            compute_stereo_pan(&listener, Vec3::new(10.0, 0.0, 0.0)),
            1.0,
            1e-5
        ));
        assert!(approx_eq(
            compute_stereo_pan(&listener, Vec3::new(-10.0, 0.0, 0.0)),
            -1.0,
            1e-5
        ));
        assert!(approx_eq(
            compute_stereo_pan(&listener, Vec3::new(0.0, 0.0, -5.0)),
            0.0,
            1e-5
        ));
    }

    #[test]
    fn multi_bus_routing_mute_and_solo() {
        let mut mixer = AudioMixer::new(48_000);
        mixer.play_voice(
            vec![0.5; 4],
            VoiceParams {
                bus: AudioBus::Sfx,
                gain: 1.0,
                pan: -1.0,
                ..VoiceParams::default()
            },
        );
        mixer.play_voice(
            vec![0.5; 4],
            VoiceParams {
                bus: AudioBus::Music,
                gain: 1.0,
                pan: 1.0,
                ..VoiceParams::default()
            },
        );

        let mut buf = [[0.0_f32; 2]; 2];
        mixer.render_frames(&mut buf);
        assert!(buf[0][0] > 0.4 && buf[0][1] > 0.4);

        // Solo SFX: Music should be silenced in the next frame.
        mixer.set_bus_solo(AudioBus::Sfx, true);
        let mut solo_buf = [[0.0_f32; 2]; 1];
        mixer.render_frames(&mut solo_buf);
        assert!(solo_buf[0][0] > 0.4);
        assert!(approx_eq(solo_buf[0][1], 0.0, 1e-5));

        // Mute Master: silence everything.
        mixer.set_bus_muted(AudioBus::Master, true);
        let mut muted_buf = [[0.0_f32; 2]; 1];
        mixer.render_frames(&mut muted_buf);
        assert_eq!(muted_buf[0], [0.0, 0.0]);
    }

    #[test]
    fn reverb_wet_send_produces_tail_after_dry_stops() {
        let mut mixer = AudioMixer::new(44_100);
        mixer.set_reverb_params(ReverbParams {
            room_size: 0.7,
            damping: 0.2,
            wet_level: 0.6,
            stereo_spread: 23,
        });
        mixer.set_bus_reverb_send(AudioBus::Sfx, 1.0);

        let mut impulse = vec![0.0_f32; 256];
        impulse[0] = 1.0;
        mixer.play_voice(
            impulse,
            VoiceParams {
                bus: AudioBus::Sfx,
                ..VoiceParams::default()
            },
        );

        let mut out = vec![[0.0_f32; 2]; 4096];
        mixer.render_frames(&mut out);

        let tail_energy: f32 = out[1000..].iter().map(|f| f[0].abs() + f[1].abs()).sum();
        assert!(
            tail_energy > 0.01,
            "expected audible reverb tail, got {tail_energy}"
        );
        assert_eq!(mixer.active_voice_count(), 0);
    }

    #[test]
    fn soft_limiter_caps_peaks_within_ceiling() {
        let params = SoftLimiterParams {
            threshold: 0.8,
            ceiling: 0.95,
            attack_ms: 1.0,
            release_ms: 50.0,
        };
        let mut limiter = SoftLimiter::new(48_000, params);

        for _ in 0..64 {
            let (l, r) = limiter.process_frame(5.0, -8.0);
            assert!(l.is_finite() && r.is_finite());
            assert!(l.abs() <= params.ceiling + 1e-6);
            assert!(r.abs() <= params.ceiling + 1e-6);
        }
        assert!(limiter.last_gain() < 0.2);

        let (nl, nr) = limiter.process_frame(f32::NAN, f32::INFINITY);
        assert!(nl.is_finite() && nr.is_finite());
    }

    #[test]
    fn looping_voice_and_stop() {
        let mut mixer = AudioMixer::new(48_000);
        let id = mixer.play_voice(
            vec![0.25, -0.25],
            VoiceParams {
                bus: AudioBus::Ui,
                looping: true,
                ..VoiceParams::default()
            },
        );
        let mut out = [[0.0_f32; 2]; 6];
        mixer.render_frames(&mut out);
        assert_eq!(mixer.active_voice_count(), 1);
        assert!(out[4][0] > 0.1);
        assert!(out[5][0] < -0.1);

        assert!(mixer.stop_voice(id));
        assert!(!mixer.stop_voice(id));
        assert_eq!(mixer.active_voice_count(), 0);
    }

    #[test]
    fn config_roundtrip_serde() {
        let mut mixer = AudioMixer::new(44_100);
        mixer.set_bus_gain(AudioBus::Music, 0.4);
        mixer.set_bus_reverb_send(AudioBus::Sfx, 0.25);

        let cfg = mixer.to_config();
        let json = serde_json::to_string(&cfg).expect("serialize config");
        let parsed: AudioMixerConfig = serde_json::from_str(&json).expect("deserialize config");
        let restored = AudioMixer::from_config(&parsed);

        assert_eq!(restored.sample_rate(), 44_100);
        assert!(approx_eq(restored.bus(AudioBus::Music).gain, 0.4, 1e-5));
        assert!(approx_eq(
            restored.bus(AudioBus::Sfx).reverb_send,
            0.25,
            1e-5
        ));
    }

    #[test]
    fn render_interleaved_matches_stereo_frames() {
        let mut mixer = AudioMixer::new(48_000);
        mixer.play_voice(
            vec![0.5; 4],
            VoiceParams {
                bus: AudioBus::Ui,
                pan: 0.5,
                ..VoiceParams::default()
            },
        );
        let mut flat = [0.0_f32; 8];
        mixer.render_interleaved(&mut flat);
        assert!(flat[0] > 0.0 && flat[1] > flat[0]);
    }
}
