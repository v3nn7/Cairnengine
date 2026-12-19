//! Keyframe `Timeline` and `Vec3` track interpolation for animations and cinematics.

use glam::Vec3;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InterpolationMode {
    Step,
    Linear,
    SmoothStep,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Vec3Keyframe {
    pub time: f32,
    pub value: Vec3,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Vec3Track {
    pub entity_id: u64,
    pub interpolation: InterpolationMode,
    pub keyframes: Vec<Vec3Keyframe>,
}

impl Vec3Track {
    pub fn new(entity_id: u64, interpolation: InterpolationMode) -> Self {
        Self {
            entity_id,
            interpolation,
            keyframes: Vec::new(),
        }
    }

    pub fn add_keyframe(&mut self, time: f32, value: Vec3) {
        self.keyframes.push(Vec3Keyframe { time, value });
        self.keyframes.sort_by(|a, b| {
            a.time
                .partial_cmp(&b.time)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
    }

    pub fn sample(&self, t: f32) -> Option<Vec3> {
        let first = self.keyframes.first()?;
        let last = self.keyframes.last()?;
        if t <= first.time {
            return Some(first.value);
        }
        if t >= last.time {
            return Some(last.value);
        }
        for pair in self.keyframes.windows(2) {
            let a = pair[0];
            let b = pair[1];
            if t >= a.time && t <= b.time {
                let span = (b.time - a.time).max(1e-6);
                let u = ((t - a.time) / span).clamp(0.0, 1.0);
                return Some(match self.interpolation {
                    InterpolationMode::Step => a.value,
                    InterpolationMode::Linear => a.value.lerp(b.value, u),
                    InterpolationMode::SmoothStep => {
                        let s = u * u * (3.0 - 2.0 * u);
                        a.value.lerp(b.value, s)
                    }
                });
            }
        }
        Some(last.value)
    }
}

/// Playback controller for multiple entity position tracks.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Timeline {
    pub duration: f32,
    pub current_time: f32,
    pub looping: bool,
    pub playing: bool,
    pub position_tracks: Vec<Vec3Track>,
}

impl Default for Timeline {
    fn default() -> Self {
        Self {
            duration: 5.0,
            current_time: 0.0,
            looping: true,
            playing: false,
            position_tracks: Vec::new(),
        }
    }
}

impl Timeline {
    pub fn advance(&mut self, dt: f32) {
        if !self.playing || self.duration <= 0.0 {
            return;
        }
        self.current_time += dt.max(0.0);
        if self.current_time > self.duration {
            if self.looping {
                self.current_time %= self.duration;
            } else {
                self.current_time = self.duration;
                self.playing = false;
            }
        }
    }

    pub fn apply_to_scene(&self, scene: &mut crate::scene::Scene) {
        for track in &self.position_tracks {
            if let Some(pos) = track.sample(self.current_time)
                && let Some(ent) = scene.entities.iter_mut().find(|e| e.id == track.entity_id)
            {
                ent.position = pos;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timeline_interpolates_and_applies_to_scene() {
        let mut scene = crate::scene::Scene::default_demo();
        let target_id = scene.entities[3].id;

        let mut track = Vec3Track::new(target_id, InterpolationMode::Linear);
        track.add_keyframe(0.0, Vec3::new(0.0, 2.0, 0.0));
        track.add_keyframe(2.0, Vec3::new(4.0, 6.0, 0.0));

        let mut tl = Timeline {
            duration: 2.0,
            current_time: 0.0,
            looping: false,
            playing: true,
            position_tracks: vec![track],
        };
        tl.advance(1.0);
        tl.apply_to_scene(&mut scene);
        let pos = scene
            .entities
            .iter()
            .find(|e| e.id == target_id)
            .unwrap()
            .position;
        assert!((pos - Vec3::new(2.0, 4.0, 0.0)).length() < 1e-4);

        tl.advance(2.0);
        assert!(!tl.playing);
        assert_eq!(tl.current_time, 2.0);
    }
}
