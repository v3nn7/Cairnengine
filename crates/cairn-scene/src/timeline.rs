//! Local translation/rotation/scale tracks, shared by editor preview and scene Play.
use crate::{
    rotation_track::RotationTrack,
    scene::{Entity, Scene},
};
use glam::{EulerRot, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InterpolationMode {
    Step,
    Linear,
    SmoothStep,
}
impl InterpolationMode {
    pub(crate) fn ease(self, u: f32) -> f32 {
        match self {
            Self::Step => 0.,
            Self::Linear => u,
            Self::SmoothStep => u * u * (3. - 2. * u),
        }
    }
}

pub(crate) fn sorted_keys<T>(keys: &[T], time: impl Fn(&T) -> f32) -> bool {
    keys.iter().all(|k| time(k).is_finite() && time(k) >= 0.)
        && keys.windows(2).all(|p| time(&p[0]) < time(&p[1]))
}
pub(crate) fn add_key<T>(keys: &mut Vec<T>, key: T, time: impl Fn(&T) -> f32) {
    let t = time(&key);
    let i = keys.partition_point(|k| time(k) < t);
    if i < keys.len() && time(&keys[i]) == t {
        keys[i] = key
    } else {
        keys.insert(i, key)
    }
}
// At exactly an interior key, STEP selects the new value, not the previous segment.
pub(crate) fn segment<T>(keys: &[T], t: f32, time: impl Fn(&T) -> f32) -> Option<(&T, &T, f32)> {
    if !t.is_finite() || keys.is_empty() {
        return None;
    }
    let i = keys.partition_point(|k| time(k) <= t);
    if i == 0 {
        return Some((&keys[0], &keys[0], 0.));
    }
    if i == keys.len() {
        return Some((&keys[i - 1], &keys[i - 1], 0.));
    }
    let a = &keys[i - 1];
    let b = &keys[i];
    let span = f64::from(time(b)) - f64::from(time(a));
    if !(span.is_finite() && span > 0.) {
        return None;
    }
    Some((
        a,
        b,
        ((f64::from(t) - f64::from(time(a))) / span).clamp(0., 1.) as f32,
    ))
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
        if time.is_finite() && time >= 0. && value.is_finite() {
            add_key(&mut self.keyframes, Vec3Keyframe { time, value }, |k| {
                k.time
            })
        }
    }
    pub fn sample(&self, t: f32) -> Option<Vec3> {
        let (a, b, u) = segment(&self.keyframes, t, |k| k.time)?;
        let u = self.interpolation.ease(u);
        let value = if u == 0. {
            a.value
        } else {
            a.value * (1. - u) + b.value * u
        };
        value.is_finite().then_some(value)
    }
    fn valid(&self) -> bool {
        sorted_keys(&self.keyframes, |k| k.time)
            && self.keyframes.iter().all(|k| k.value.is_finite())
    }
}

/// A clip bound to stable scene entity IDs. Missing transform channels leave rest values unchanged.
/// Scene Play evaluates a runtime copy; authored time and curves are not overwritten.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Timeline {
    pub duration: f32,
    pub current_time: f32,
    pub looping: bool,
    pub playing: bool,
    pub position_tracks: Vec<Vec3Track>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rotation_tracks: Vec<RotationTrack>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub scale_tracks: Vec<Vec3Track>,
}
impl Default for Timeline {
    fn default() -> Self {
        Self {
            duration: 5.,
            current_time: 0.,
            looping: true,
            playing: false,
            position_tracks: Vec::new(),
            rotation_tracks: Vec::new(),
            scale_tracks: Vec::new(),
        }
    }
}
impl Timeline {
    /// Reject malformed authored clips up front, before an invalid sampled pose can enter Play.
    pub fn validate(&self) -> Result<(), String> {
        if !self.duration.is_finite()
            || self.duration <= 0.
            || !self.current_time.is_finite()
            || self.current_time < 0.
            || self.current_time > self.duration
        {
            return Err(
                "timeline: expected a positive finite duration and time within the clip".into(),
            );
        }
        for (channel, tracks) in [
            ("position", &self.position_tracks),
            ("scale", &self.scale_tracks),
        ] {
            let mut seen = HashSet::new();
            for t in tracks {
                if !seen.insert(t.entity_id) || !t.valid() {
                    return Err(format!(
                        "invalid or duplicate {channel} track on entity {}",
                        t.entity_id
                    ));
                }
            }
        }
        let mut seen = HashSet::new();
        for t in &self.rotation_tracks {
            if !seen.insert(t.entity_id) || !t.valid() {
                return Err(format!(
                    "invalid or duplicate rotation track on entity {}",
                    t.entity_id
                ));
            }
        }
        Ok(())
    }
    pub fn advance(&mut self, dt: f32) {
        if !self.playing || !dt.is_finite() || dt <= 0. {
            return;
        }
        if !self.duration.is_finite() || self.duration <= 0. || !self.current_time.is_finite() {
            self.playing = false;
            return;
        }
        let next = f64::from(self.current_time) + f64::from(dt);
        let duration = f64::from(self.duration);
        if self.looping {
            self.current_time = next.rem_euclid(duration) as f32;
        } else if next >= duration {
            self.current_time = self.duration;
            self.playing = false;
        } else {
            self.current_time = next as f32;
        }
    }
    pub fn apply_to_scene(&self, scene: &mut Scene) {
        self.apply_to_entities(&mut scene.entities)
    }
    pub fn apply_to_entities(&self, entities: &mut [Entity]) {
        if self.position_tracks.is_empty()
            && self.rotation_tracks.is_empty()
            && self.scale_tracks.is_empty()
        {
            return;
        }
        let index: HashMap<_, _> = entities
            .iter()
            .enumerate()
            .map(|(i, e)| (e.id, i))
            .collect();
        for t in &self.position_tracks {
            if let (Some(&i), Some(v)) = (index.get(&t.entity_id), t.sample(self.current_time)) {
                entities[i].position = v
            }
        }
        for t in &self.rotation_tracks {
            if let (Some(&i), Some(q)) = (index.get(&t.entity_id), t.sample(self.current_time)) {
                let (y, x, z) = q.to_euler(EulerRot::YXZ);
                entities[i].rotation_deg =
                    Vec3::new(x.to_degrees(), y.to_degrees(), z.to_degrees());
            }
        }
        for t in &self.scale_tracks {
            if let (Some(&i), Some(v)) = (index.get(&t.entity_id), t.sample(self.current_time)) {
                entities[i].scale = v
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
            ..Timeline::default()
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
