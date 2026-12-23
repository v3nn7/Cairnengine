//! A command prepares at most one validated replacement for Scene::play_timeline.
//! Times are exact imported timestamps. Only gestures on the ruler use frame snapping.
use cairn_scene::{InterpolationMode, RotationTrack, Timeline, Vec3Track};
use glam::{EulerRot, Quat, Vec3};

#[derive(Debug, Copy, Clone, Default, PartialEq, Eq)]
pub(super) enum Channel {
    #[default]
    Position,
    Rotation,
    Scale,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub(super) struct Lane {
    pub node: u64,
    pub channel: Channel,
}

#[derive(Clone, Copy)]
pub(super) enum Track<'a> {
    Vector(&'a Vec3Track),
    Rotation(&'a RotationTrack),
}

pub(super) fn degrees(q: Quat) -> Vec3 {
    let (y, x, z) = q.normalize().to_euler(EulerRot::YXZ);
    Vec3::new(x.to_degrees(), y.to_degrees(), z.to_degrees())
}

impl<'a> Track<'a> {
    pub fn mode(self) -> InterpolationMode {
        match self {
            Self::Vector(t) => t.interpolation,
            Self::Rotation(t) => t.interpolation,
        }
    }

    pub fn times(self) -> impl DoubleEndedIterator<Item = f32> + Clone + 'a {
        let (v, r) = match self {
            Self::Vector(t) => (t.keyframes.as_slice(), &[][..]),
            Self::Rotation(t) => (&[][..], t.keyframes.as_slice()),
        };
        v.iter().map(|k| k.time).chain(r.iter().map(|k| k.time))
    }

    pub fn sample(self, time: f32) -> Option<Vec3> {
        match self {
            Self::Vector(t) => t.sample(time),
            Self::Rotation(t) => t.sample(time).map(degrees),
        }
    }

    pub fn contains(self, time: f32) -> bool {
        let cmp = |t: f32| {
            if t == time {
                std::cmp::Ordering::Equal
            } else {
                t.total_cmp(&time)
            }
        };
        match self {
            Self::Vector(t) => t.keyframes.binary_search_by(|k| cmp(k.time)).is_ok(),
            Self::Rotation(t) => t.keyframes.binary_search_by(|k| cmp(k.time)).is_ok(),
        }
    }
}

impl Lane {
    pub fn track(self, clip: &Timeline) -> Option<Track<'_>> {
        let tracks = match self.channel {
            Channel::Position => &clip.position_tracks,
            Channel::Scale => &clip.scale_tracks,
            Channel::Rotation => {
                return clip
                    .rotation_tracks
                    .iter()
                    .find(|t| t.entity_id == self.node)
                    .map(Track::Rotation);
            }
        };
        tracks
            .iter()
            .find(|t| t.entity_id == self.node)
            .map(Track::Vector)
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Edit {
    Set(Lane, f32, Vec3),
    Move(Lane, f32, f32),
    Delete(Lane, f32),
    Interpolate(Lane, InterpolationMode),
    Duration(f32),
    Loop(bool),
    AutoPlay(bool),
}

fn in_clip(clip: &Timeline, t: f32) -> Result<(), String> {
    if !(0.0..=clip.duration).contains(&t) {
        return Err("Key time is outside the clip.".into());
    }
    Ok(())
}

impl Edit {
    pub fn prepare(self, clip: &Timeline) -> Result<Option<Timeline>, String> {
        clip.validate()?;
        let mut next = clip.clone();
        match self {
            Self::Duration(d) => {
                if d == clip.duration {
                    return Ok(None);
                }
                if !d.is_finite() || d <= 0.0 {
                    return Err("Duration must be positive.".into());
                }
                let last = clip
                    .position_tracks
                    .iter()
                    .chain(&clip.scale_tracks)
                    .filter_map(|t| t.keyframes.last().map(|k| k.time))
                    .chain(
                        clip.rotation_tracks
                            .iter()
                            .filter_map(|t| t.keyframes.last().map(|k| k.time)),
                    )
                    .fold(clip.current_time, f32::max);
                if d < last {
                    return Err(format!(
                        "Duration must include the last key and start time ({last:.3}s)."
                    ));
                }
                next.duration = d;
            }
            Self::Loop(value) => {
                if value == clip.looping {
                    return Ok(None);
                }
                next.looping = value;
            }
            Self::AutoPlay(value) => {
                if value == clip.playing {
                    return Ok(None);
                }
                next.playing = value;
            }
            Self::Set(lane, time, xyz) => {
                in_clip(clip, time)?;
                if !xyz.is_finite() {
                    return Err("Expected finite XYZ values.".into());
                }
                if let Some(t) = lane.track(clip)
                    && t.contains(time)
                    && t.sample(time) == Some(xyz)
                {
                    return Ok(None);
                }
                if lane.channel == Channel::Rotation {
                    let tracks = &mut next.rotation_tracks;
                    let i = tracks
                        .iter()
                        .position(|t| t.entity_id == lane.node)
                        .unwrap_or_else(|| {
                            tracks.push(RotationTrack::new(lane.node, InterpolationMode::Linear));
                            tracks.len() - 1
                        });
                    let q = Quat::from_euler(
                        EulerRot::YXZ,
                        xyz.y.to_radians(),
                        xyz.x.to_radians(),
                        xyz.z.to_radians(),
                    );
                    if !tracks[i].add_keyframe(time, q) {
                        return Err("Invalid rotation.".into());
                    }
                } else {
                    let tracks = if lane.channel == Channel::Position {
                        &mut next.position_tracks
                    } else {
                        &mut next.scale_tracks
                    };
                    let i = tracks
                        .iter()
                        .position(|t| t.entity_id == lane.node)
                        .unwrap_or_else(|| {
                            tracks.push(Vec3Track::new(lane.node, InterpolationMode::Linear));
                            tracks.len() - 1
                        });
                    tracks[i].add_keyframe(time, xyz);
                }
            }
            Self::Move(lane, ..) | Self::Delete(lane, _) | Self::Interpolate(lane, _) => {
                let track = lane.track(clip).ok_or("Track no longer exists.")?;
                if let Self::Move(_, from, to) = self {
                    in_clip(clip, to)?;
                    if from == to {
                        return Ok(None);
                    }
                    if track.contains(to) {
                        return Err("Destination already has a key.".into());
                    }
                }
                if let Self::Interpolate(_, mode) = self
                    && mode == track.mode()
                {
                    return Ok(None);
                }
                if lane.channel == Channel::Rotation {
                    let tracks = &mut next.rotation_tracks;
                    let i = tracks
                        .iter()
                        .position(|t| t.entity_id == lane.node)
                        .ok_or("Missing rotation track.")?;
                    let t = &mut tracks[i];
                    self.update(track, &mut t.interpolation, &mut t.keyframes, |k| {
                        &mut k.time
                    })?;
                    if t.keyframes.is_empty() && matches!(self, Self::Delete(..)) {
                        tracks.remove(i);
                    }
                } else {
                    let tracks = if lane.channel == Channel::Position {
                        &mut next.position_tracks
                    } else {
                        &mut next.scale_tracks
                    };
                    let i = tracks
                        .iter()
                        .position(|t| t.entity_id == lane.node)
                        .ok_or("Missing vector track.")?;
                    let t = &mut tracks[i];
                    self.update(track, &mut t.interpolation, &mut t.keyframes, |k| {
                        &mut k.time
                    })?;
                    if t.keyframes.is_empty() && matches!(self, Self::Delete(..)) {
                        tracks.remove(i);
                    }
                }
            }
        }
        next.validate()?;
        Ok(Some(next))
    }

    // Keep the original quaternion bits, even for imported non-unit quaternions.
    // A drag changes time only. Never round-trip rotation through the Euler inspector.
    fn update<K>(
        self,
        source: Track<'_>,
        mode: &mut InterpolationMode,
        keys: &mut Vec<K>,
        timestamp: fn(&mut K) -> &mut f32,
    ) -> Result<(), String> {
        match self {
            Self::Interpolate(_, new_mode) => *mode = new_mode,
            Self::Move(_, from, _) | Self::Delete(_, from) => {
                let index = source
                    .times()
                    .position(|t| t == from)
                    .ok_or("Key no longer exists.")?;
                let mut key = keys.remove(index);
                if let Self::Move(_, _, to) = self {
                    *timestamp(&mut key) = to;
                    let destination = source
                        .times()
                        .take_while(|&t| t < to)
                        .filter(|&t| t != from)
                        .count();
                    keys.insert(destination, key);
                }
            }
            _ => unreachable!("only existing-key edits call update"),
        }
        Ok(())
    }
}
