use crate::{
    InterpolationMode, RotationTrack, Skeleton, Timeline, Vec3Track, scene_graph_eval::Transform,
};
use anyhow::{Result, ensure};
use glam::{Mat4, Vec3};
use std::collections::{BTreeMap, BTreeSet};

/// A single local-space sample with one STEP key per controlled channel.
/// Uncontrolled channels are deliberately absent so physics and other layers
/// retain ownership. Missing channels within a state use the captured rest pose.
#[derive(Clone, Debug)]
pub struct BlendPose(Timeline);

impl BlendPose {
    /// Apply with Timeline::apply_to_entities, or bind to a Skeleton directly.
    pub fn timeline(&self) -> &Timeline {
        &self.0
    }

    /// Exact joint order and mesh space come from the engine's SkinSampler.
    /// Rebinds the snapshot on each call because SkinSampler borrows immutable curves.
    /// Publish only complete results. On failure the previous palette survives.
    pub fn write_palette(&self, rig: &Skeleton, out: &mut [Mat4]) -> Result<()> {
        self.write_layered_palette(rig, &[], &[], out).map(|_| ())
    }

    /// Compose overlays and rig-space limb goals with the displayed crossfade.
    /// On success copies the whole mesh-local palette and returns the sampled mesh transform.
    pub fn write_layered_palette(
        &self,
        rig: &Skeleton,
        layers: &[crate::next_26_animation_layers::Layer<'_>],
        goals: &[crate::next_25_limb_ik::LimbGoal<'_>],
        out: &mut [Mat4],
    ) -> Result<Mat4> {
        ensure!(out.len() == rig.joint_count(), "incorrect palette size");
        let mut sampler = rig.bind_clip(&self.0)?;
        out.copy_from_slice(sampler.sample_layered_ik_at(0., layers, goals)?);
        Ok(sampler.sampled_mesh_world())
    }

    pub(super) fn bind(
        states: &mut BTreeMap<String, Timeline>,
        rest: impl IntoIterator<Item = (u64, Transform)>,
    ) -> Result<Self> {
        let mut nodes = BTreeMap::new();
        for (id, tr) in rest {
            let n = tr.rotation.length_squared();
            ensure!(
                tr.translation.is_finite() && tr.scale.is_finite() && n.is_finite() && n > 1e-12,
                "invalid rest transform on node {id}"
            );
            ensure!(nodes.insert(id, tr).is_none(), "duplicate rest node {id}");
        }

        // Compile a fixed channel order once, independent of input and joint order.
        // Empty tracks have the same meaning as absent tracks in Timeline.
        let mut positions = BTreeSet::new();
        let mut rotations = BTreeSet::new();
        let mut scales = BTreeSet::new();
        for clip in states.values_mut() {
            clip.position_tracks.retain(|t| !t.keyframes.is_empty());
            clip.rotation_tracks.retain(|t| !t.keyframes.is_empty());
            clip.scale_tracks.retain(|t| !t.keyframes.is_empty());
            positions.extend(clip.position_tracks.iter().map(|t| t.entity_id));
            rotations.extend(clip.rotation_tracks.iter().map(|t| t.entity_id));
            scales.extend(clip.scale_tracks.iter().map(|t| t.entity_id));
        }
        let mut layout = Timeline::default();
        for (id, tr) in nodes {
            if positions.contains(&id) {
                layout.position_tracks.push(constant(id, tr.translation));
            }
            if rotations.contains(&id) {
                let mut track = RotationTrack::new(id, InterpolationMode::Step);
                ensure!(
                    track.add_keyframe(0., tr.rotation),
                    "invalid rest rotation on node {id}"
                );
                layout.rotation_tracks.push(track);
            }
            if scales.contains(&id) {
                layout.scale_tracks.push(constant(id, tr.scale));
            }
        }

        for clip in states.values_mut() {
            align(&mut clip.position_tracks, &layout.position_tracks, |t| {
                t.entity_id
            });
            align(&mut clip.rotation_tracks, &layout.rotation_tracks, |t| {
                t.entity_id
            });
            align(&mut clip.scale_tracks, &layout.scale_tracks, |t| {
                t.entity_id
            });
        }
        Ok(Self(layout))
    }

    pub(super) fn mix(
        &mut self,
        (a, ta): (&Timeline, f32),
        (b, tb): (&Timeline, f32),
        weight: f32,
    ) {
        for (out, left, right) in [
            (
                &mut self.0.position_tracks,
                &a.position_tracks,
                &b.position_tracks,
            ),
            (&mut self.0.scale_tracks, &a.scale_tracks, &b.scale_tracks),
        ] {
            for ((dst, l), r) in out.iter_mut().zip(left).zip(right) {
                let sample = |t: &Vec3Track, time| t.sample(time).unwrap_or(t.keyframes[0].value);
                dst.keyframes[0].value = if weight <= 0. {
                    sample(l, ta)
                } else if weight >= 1. {
                    sample(r, tb)
                } else {
                    let x = sample(l, ta);
                    let y = sample(r, tb);
                    // Convex combination avoids overflow in y - x.
                    x * (1. - weight) + y * weight
                };
            }
        }
        for ((dst, l), r) in self
            .0
            .rotation_tracks
            .iter_mut()
            .zip(&a.rotation_tracks)
            .zip(&b.rotation_tracks)
        {
            let sample = |t: &RotationTrack, time| {
                t.sample(time)
                    .unwrap_or_else(|| t.keyframes[0].value.normalize())
            };
            dst.keyframes[0].value = if weight <= 0. {
                sample(l, ta)
            } else if weight >= 1. {
                sample(r, tb)
            } else {
                let x = sample(l, ta);
                let y = sample(r, tb);
                let y = if x.dot(y) < 0. { -y } else { y };
                x.slerp(y, weight).normalize()
            };
        }
    }
}

fn constant(id: u64, value: Vec3) -> Vec3Track {
    let mut track = Vec3Track::new(id, InterpolationMode::Step);
    track.add_keyframe(0., value);
    track
}

// Move original curves into layout order to avoid per-tick channel lookups.
fn align<T: Clone>(tracks: &mut Vec<T>, layout: &[T], id: impl Fn(&T) -> u64) {
    let mut input: BTreeMap<_, _> = tracks.drain(..).map(|t| (id(&t), t)).collect();
    tracks.extend(
        layout
            .iter()
            .map(|rest| input.remove(&id(rest)).unwrap_or_else(|| rest.clone())),
    );
}
