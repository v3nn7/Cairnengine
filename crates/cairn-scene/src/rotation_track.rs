//! Quaternion animation of a scene node in local space. Values are XYZW (as in glTF).
use crate::timeline::{InterpolationMode, add_key, segment};
use glam::Quat;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct RotationKeyframe {
    pub time: f32,
    pub value: Quat,
}

/// Shortest-arc spherical interpolation. SmoothStep is Cairn easing, not glTF CUBICSPLINE.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RotationTrack {
    pub entity_id: u64,
    pub interpolation: InterpolationMode,
    pub keyframes: Vec<RotationKeyframe>,
}

fn normalized(q: Quat) -> Option<Quat> {
    let n = q.length_squared();
    if !q.is_finite() || !n.is_finite() || n < 1e-12 {
        return None;
    }
    Some(q.normalize())
}

impl RotationTrack {
    pub fn new(entity_id: u64, interpolation: InterpolationMode) -> Self {
        Self {
            entity_id,
            interpolation,
            keyframes: Vec::new(),
        }
    }
    /// Inserts in order or replaces the value at exactly the same timestamp.
    pub fn add_keyframe(&mut self, time: f32, value: Quat) -> bool {
        let Some(value) = normalized(value) else {
            return false;
        };
        if !time.is_finite() || time < 0.0 {
            return false;
        }
        add_key(&mut self.keyframes, RotationKeyframe { time, value }, |k| {
            k.time
        });
        true
    }
    pub fn sample(&self, time: f32) -> Option<Quat> {
        let (a, b, u) = segment(&self.keyframes, time, |k| k.time)?;
        let a = normalized(a.value)?;
        if u == 0.0 || self.interpolation == InterpolationMode::Step {
            return Some(a);
        }
        let mut b = normalized(b.value)?;
        if a.dot(b) < 0.0 {
            b = -b;
        }
        normalized(a.slerp(b, self.interpolation.ease(u)))
    }
    pub(crate) fn valid(&self) -> bool {
        crate::timeline::sorted_keys(&self.keyframes, |k| k.time)
            && self.keyframes.iter().all(|k| normalized(k.value).is_some())
    }
}
