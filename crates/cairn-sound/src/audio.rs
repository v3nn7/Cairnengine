//! Spatial audio runtime (`AudioWorld` and `SpatialAcoustics`) for Cairn Engine.

use cairn_scene::scene::Scene;
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::f32::consts::FRAC_PI_4;

/// Listener orientation and position used for 3D attenuation and stereo panning.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AudioListener {
    pub position: Vec3,
    pub forward: Vec3,
    pub right: Vec3,
}

impl Default for AudioListener {
    fn default() -> Self {
        Self {
            position: Vec3::ZERO,
            forward: Vec3::NEG_Z,
            right: Vec3::X,
        }
    }
}

impl AudioListener {
    pub fn new(position: Vec3, forward: Vec3, right: Vec3) -> Self {
        let forward = forward.normalize_or(Vec3::NEG_Z);
        let right = right
            .normalize_or_zero()
            .try_normalize()
            .unwrap_or_else(|| forward.cross(Vec3::Y).normalize_or(Vec3::X));
        Self {
            position,
            forward,
            right,
        }
    }

    /// Constructs a listener deriving `right` from `forward x UP`.
    pub fn from_position_forward(position: Vec3, forward: Vec3) -> Self {
        let forward = forward.normalize_or(Vec3::NEG_Z);
        let right = forward.cross(Vec3::Y).normalize_or(Vec3::X);
        Self {
            position,
            forward,
            right,
        }
    }
}

/// Evaluated spatialization parameters for a single audio source.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SpatialSample {
    pub distance: f32,
    pub attenuation: f32,
    /// Stereo pan in `[-1.0, 1.0]` (`-1.0` = hard left, `0.0` = center, `1.0` = hard right).
    pub pan: f32,
    pub left_gain: f32,
    pub right_gain: f32,
}

/// Distance attenuation and stereo panning model for 3D audio sources.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SpatialAcoustics {
    /// Distance within which the source plays at full gain.
    pub min_distance: f32,
    /// Distance at which the source attenuates completely to zero.
    pub max_distance: f32,
    /// Exponent controlling the attenuation curve (`1.0` = linear).
    pub rolloff: f32,
}

impl Default for SpatialAcoustics {
    fn default() -> Self {
        Self {
            min_distance: 1.0,
            max_distance: 50.0,
            rolloff: 1.0,
        }
    }
}

impl SpatialAcoustics {
    pub fn new(min_distance: f32, max_distance: f32, rolloff: f32) -> Self {
        let min_distance = min_distance.max(0.0);
        let max_distance = max_distance.max(min_distance);
        let rolloff = rolloff.max(0.0);
        Self {
            min_distance,
            max_distance,
            rolloff,
        }
    }

    /// Computes distance attenuation factor in `[0.0, 1.0]`.
    pub fn attenuation(&self, distance: f32) -> f32 {
        let d = distance.max(0.0);
        if d <= self.min_distance {
            return 1.0;
        }
        let span = self.max_distance - self.min_distance;
        if span <= f32::EPSILON || d >= self.max_distance {
            return 0.0;
        }
        let t = (1.0 - (d - self.min_distance) / span).clamp(0.0, 1.0);
        t.powf(self.rolloff.max(0.0))
    }

    /// Computes stereo pan in `[-1.0, 1.0]` from the listener's forward and right vectors.
    pub fn stereo_pan(&self, listener: &AudioListener, source_pos: Vec3) -> f32 {
        let to_source = source_pos - listener.position;
        if to_source.length_squared() <= f32::EPSILON {
            return 0.0;
        }
        let dir = to_source.normalize();
        let forward = listener.forward.normalize_or(Vec3::NEG_Z);
        let right = listener
            .right
            .try_normalize()
            .unwrap_or_else(|| forward.cross(Vec3::Y).normalize_or(Vec3::X));
        // Project onto the horizontal listener basis defined by forward and right so
        // sources directly ahead/behind pan to center (0.0) and left/right pan to -1/+1.
        let right_proj = dir.dot(right);
        let fwd_proj = dir.dot(forward);
        let horiz_len = (right_proj * right_proj + fwd_proj * fwd_proj).sqrt();
        if horiz_len <= f32::EPSILON {
            return 0.0;
        }
        (right_proj / horiz_len).clamp(-1.0, 1.0)
    }

    /// Computes equal-power stereo gains `(left, right)` scaled by distance attenuation and volume.
    pub fn stereo_gains(
        &self,
        listener: &AudioListener,
        source_pos: Vec3,
        volume: f32,
    ) -> (f32, f32) {
        let sample = self.evaluate(listener, source_pos, volume);
        (sample.left_gain, sample.right_gain)
    }

    /// Evaluates distance, attenuation, pan, and equal-power stereo gains.
    pub fn evaluate(
        &self,
        listener: &AudioListener,
        source_pos: Vec3,
        volume: f32,
    ) -> SpatialSample {
        let distance = (source_pos - listener.position).length();
        let attenuation = self.attenuation(distance);
        let pan = self.stereo_pan(listener, source_pos);
        let gain = attenuation * volume.clamp(0.0, 1.0);
        // Equal-power pan law: angle ranges from 0 (left) through PI/4 (center) to PI/2 (right).
        let angle = (pan + 1.0) * FRAC_PI_4;
        let left_gain = gain * angle.cos();
        let right_gain = gain * angle.sin();
        SpatialSample {
            distance,
            attenuation,
            pan,
            left_gain,
            right_gain,
        }
    }
}

/// Runtime playback and spatial state for a single entity audio voice.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioVoiceState {
    pub entity_id: u64,
    pub clip: String,
    pub position: Vec3,
    pub volume: f32,
    pub looping: bool,
    pub active: bool,
    pub elapsed_sec: f32,
    pub duration_sec: Option<f32>,
    pub attenuation: f32,
    pub pan: f32,
    pub left_gain: f32,
    pub right_gain: f32,
}

/// Lightweight 3D audio world tracking active voices, playback state, and spatial mixing.
#[derive(Debug, Clone)]
pub struct AudioWorld {
    pub listener: AudioListener,
    pub acoustics: SpatialAcoustics,
    pub master_volume: f32,
    voices: BTreeMap<u64, AudioVoiceState>,
}

impl Default for AudioWorld {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioWorld {
    pub fn new() -> Self {
        Self {
            listener: AudioListener::default(),
            acoustics: SpatialAcoustics::default(),
            master_volume: 1.0,
            voices: BTreeMap::new(),
        }
    }

    pub fn set_listener(&mut self, listener: AudioListener) {
        self.listener = listener;
    }

    /// Inserts or updates an audio voice and recomputes its spatial gains.
    pub fn set_source(
        &mut self,
        entity_id: u64,
        clip: impl Into<String>,
        position: Vec3,
        volume: f32,
        looping: bool,
        active: bool,
    ) {
        let clip = clip.into();
        let volume = volume.clamp(0.0, 1.0);
        let sample = self.acoustics.evaluate(
            &self.listener,
            position,
            volume * self.master_volume.clamp(0.0, 1.0),
        );
        let entry = self
            .voices
            .entry(entity_id)
            .or_insert_with(|| AudioVoiceState {
                entity_id,
                clip: clip.clone(),
                position,
                volume,
                looping,
                active,
                elapsed_sec: 0.0,
                duration_sec: None,
                attenuation: sample.attenuation,
                pan: sample.pan,
                left_gain: sample.left_gain,
                right_gain: sample.right_gain,
            });
        entry.clip = clip;
        entry.position = position;
        entry.volume = volume;
        entry.looping = looping;
        entry.active = active;
        entry.attenuation = sample.attenuation;
        entry.pan = sample.pan;
        entry.left_gain = sample.left_gain;
        entry.right_gain = sample.right_gain;
    }

    pub fn set_source_duration(&mut self, entity_id: u64, duration_sec: Option<f32>) -> bool {
        let Some(voice) = self.voices.get_mut(&entity_id) else {
            return false;
        };
        voice.duration_sec = duration_sec.map(|d| d.max(0.0));
        true
    }

    pub fn play(&mut self, entity_id: u64) -> bool {
        let Some(voice) = self.voices.get_mut(&entity_id) else {
            return false;
        };
        voice.active = true;
        true
    }

    pub fn pause(&mut self, entity_id: u64) -> bool {
        let Some(voice) = self.voices.get_mut(&entity_id) else {
            return false;
        };
        voice.active = false;
        true
    }

    pub fn stop(&mut self, entity_id: u64) -> bool {
        let Some(voice) = self.voices.get_mut(&entity_id) else {
            return false;
        };
        voice.active = false;
        voice.elapsed_sec = 0.0;
        true
    }

    pub fn set_volume(&mut self, entity_id: u64, volume: f32) -> bool {
        let Some(voice) = self.voices.get_mut(&entity_id) else {
            return false;
        };
        voice.volume = volume.clamp(0.0, 1.0);
        true
    }

    pub fn set_looping(&mut self, entity_id: u64, looping: bool) -> bool {
        let Some(voice) = self.voices.get_mut(&entity_id) else {
            return false;
        };
        voice.looping = looping;
        true
    }

    pub fn remove(&mut self, entity_id: u64) -> Option<AudioVoiceState> {
        self.voices.remove(&entity_id)
    }

    pub fn voice(&self, entity_id: u64) -> Option<&AudioVoiceState> {
        self.voices.get(&entity_id)
    }

    pub fn voices(&self) -> impl Iterator<Item = &AudioVoiceState> {
        self.voices.values()
    }

    pub fn active_voices(&self) -> Vec<&AudioVoiceState> {
        self.voices.values().filter(|v| v.active).collect()
    }

    pub fn clear(&mut self) {
        self.voices.clear();
    }

    /// Synchronizes voices from entities with `AudioSourceComponent` in `scene`.
    /// Existing voices keep their runtime `active` and `elapsed_sec` state.
    pub fn sync_scene(&mut self, scene: &Scene) {
        let mut seen = BTreeSet::new();
        for ent in &scene.entities {
            let Some(src) = &ent.audio_source else {
                continue;
            };
            seen.insert(ent.id);
            if let Some(voice) = self.voices.get_mut(&ent.id) {
                voice.clip = src.clip.clone();
                voice.position = ent.position;
                voice.volume = src.volume.clamp(0.0, 1.0);
                voice.looping = src.looping;
            } else {
                self.set_source(
                    ent.id,
                    src.clip.clone(),
                    ent.position,
                    src.volume,
                    src.looping,
                    src.play_on_awake,
                );
            }
        }
        self.voices.retain(|id, _| seen.contains(id));
    }

    /// Advances playback time for active voices and recomputes spatial attenuation and panning.
    pub fn step(&mut self, dt: f32) {
        let dt = dt.max(0.0);
        let master = self.master_volume.clamp(0.0, 1.0);
        for voice in self.voices.values_mut() {
            if voice.active && dt > 0.0 {
                voice.elapsed_sec += dt;
                if let Some(duration) = voice.duration_sec
                    && duration > 0.0
                    && voice.elapsed_sec >= duration
                {
                    if voice.looping {
                        voice.elapsed_sec %= duration;
                    } else {
                        voice.elapsed_sec = duration;
                        voice.active = false;
                    }
                }
            }
            let effective_vol = if voice.active {
                voice.volume * master
            } else {
                0.0
            };
            let sample = self
                .acoustics
                .evaluate(&self.listener, voice.position, effective_vol);
            voice.attenuation = sample.attenuation;
            voice.pan = sample.pan;
            voice.left_gain = sample.left_gain;
            voice.right_gain = sample.right_gain;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cairn_scene::scene::AudioSourceComponent;

    fn approx(a: f32, b: f32, eps: f32) -> bool {
        (a - b).abs() <= eps
    }

    #[test]
    fn attenuation_respects_min_max_and_rolloff() {
        let acoustics = SpatialAcoustics::new(2.0, 12.0, 1.0);
        assert!(approx(acoustics.attenuation(0.0), 1.0, 1e-5));
        assert!(approx(acoustics.attenuation(2.0), 1.0, 1e-5));
        assert!(approx(acoustics.attenuation(7.0), 0.5, 1e-5));
        assert!(approx(acoustics.attenuation(12.0), 0.0, 1e-5));
        assert!(approx(acoustics.attenuation(25.0), 0.0, 1e-5));

        let quadratic = SpatialAcoustics::new(2.0, 12.0, 2.0);
        assert!(approx(quadratic.attenuation(7.0), 0.25, 1e-5));
    }

    #[test]
    fn stereo_pan_uses_listener_forward_and_right_vectors() {
        let acoustics = SpatialAcoustics::default();
        let listener = AudioListener::new(Vec3::ZERO, Vec3::NEG_Z, Vec3::X);

        assert!(approx(
            acoustics.stereo_pan(&listener, Vec3::new(0.0, 0.0, -5.0)),
            0.0,
            1e-5
        ));
        assert!(approx(
            acoustics.stereo_pan(&listener, Vec3::new(5.0, 0.0, 0.0)),
            1.0,
            1e-5
        ));
        assert!(approx(
            acoustics.stereo_pan(&listener, Vec3::new(-5.0, 0.0, 0.0)),
            -1.0,
            1e-5
        ));
        assert!(approx(
            acoustics.stereo_pan(&listener, Vec3::ZERO),
            0.0,
            1e-5
        ));

        // Rotated listener facing +X with right vector +Z.
        let rotated = AudioListener::from_position_forward(Vec3::ZERO, Vec3::X);
        assert!(approx(
            acoustics.stereo_pan(&rotated, Vec3::new(0.0, 0.0, 4.0)),
            1.0,
            1e-5
        ));
        assert!(approx(
            acoustics.stereo_pan(&rotated, Vec3::new(0.0, 0.0, -4.0)),
            -1.0,
            1e-5
        ));
    }

    #[test]
    fn equal_power_gains_balance_correctly() {
        let acoustics = SpatialAcoustics::new(1.0, 20.0, 1.0);
        let listener = AudioListener::default();

        let (l_right, r_right) = acoustics.stereo_gains(&listener, Vec3::new(1.0, 0.0, 0.0), 0.8);
        assert!(approx(l_right, 0.0, 1e-5));
        assert!(approx(r_right, 0.8, 1e-5));

        let (l_center, r_center) =
            acoustics.stereo_gains(&listener, Vec3::new(0.0, 0.0, -1.0), 1.0);
        assert!(approx(l_center, r_center, 1e-5));
        assert!(approx(l_center * l_center + r_center * r_center, 1.0, 1e-5));
    }

    #[test]
    fn world_playback_loop_and_stop_states() {
        let mut world = AudioWorld::new();
        world.acoustics = SpatialAcoustics::new(1.0, 11.0, 1.0);
        world.set_source(1, "wind.wav", Vec3::new(6.0, 0.0, 0.0), 0.8, true, true);
        world.set_source_duration(1, Some(2.0));

        world.set_source(2, "hit.wav", Vec3::new(0.0, 0.0, -1.0), 1.0, false, true);
        world.set_source_duration(2, Some(1.0));

        world.step(1.5);

        let v1 = world.voice(1).unwrap();
        assert!(v1.active);
        assert!(approx(v1.elapsed_sec, 1.5, 1e-5));
        assert!(approx(v1.attenuation, 0.5, 1e-5));
        assert!(approx(v1.pan, 1.0, 1e-5));
        assert!(approx(v1.right_gain, 0.4, 1e-5));

        let v2 = world.voice(2).unwrap();
        assert!(!v2.active);
        assert!(approx(v2.elapsed_sec, 1.0, 1e-5));
        assert!(approx(v2.left_gain, 0.0, 1e-5));
        assert!(approx(v2.right_gain, 0.0, 1e-5));

        // Looping voice wraps elapsed time cleanly.
        world.step(1.0);
        let v1 = world.voice(1).unwrap();
        assert!(v1.active);
        assert!(approx(v1.elapsed_sec, 0.5, 1e-5));

        // Pause preserves elapsed time, stop resets it.
        assert!(world.pause(1));
        assert!(!world.voice(1).unwrap().active);
        assert!(approx(world.voice(1).unwrap().elapsed_sec, 0.5, 1e-5));
        assert!(world.stop(1));
        assert!(approx(world.voice(1).unwrap().elapsed_sec, 0.0, 1e-5));
    }

    #[test]
    fn world_syncs_from_scene_audio_source_components() {
        let mut scene = Scene::default();
        let ent_id = scene.add_cube("Speaker", Vec3::new(3.0, 0.0, 0.0));
        let ent = scene
            .entities
            .iter_mut()
            .find(|e| e.id == ent_id)
            .expect("added cube entity");
        ent.audio_source = Some(AudioSourceComponent {
            clip: "beacon.wav".to_string(),
            volume: 0.6,
            looping: true,
            play_on_awake: true,
        });

        let mut world = AudioWorld::new();
        world.sync_scene(&scene);
        world.step(0.25);

        let voice = world.voice(ent_id).expect("voice synced from scene");
        assert_eq!(voice.clip, "beacon.wav");
        assert!(voice.active);
        assert!(voice.looping);
        assert!(approx(voice.volume, 0.6, 1e-5));
        assert_eq!(world.active_voices().len(), 1);

        // Removing the component from the scene removes the voice on next sync.
        scene.entities.retain(|e| e.id != ent_id);
        world.sync_scene(&scene);
        assert!(world.voice(ent_id).is_none());
    }
}
