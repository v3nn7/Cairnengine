//! Authored per-actor state machines. Each owns only its keyed channels, not a second
//! animation clock for every entity in the scene. The scene's saved clips are untouched.
use crate::next_24_animation_blend::{BlendPlayer, BlendPose, entity_rest};
use crate::{Entity, PlaySession, Scene, Timeline};
use anyhow::{Context, Result, ensure};
use cairn_base::AnimatorStateMachine;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActorAnimation {
    /// Stable scene entity whose descendants may be animated by these clips.
    pub actor: u64,
    pub machine: AnimatorStateMachine,
    pub clips: BTreeMap<String, Timeline>,
    #[serde(default = "default_fade")]
    pub fade_seconds: f32,
}
fn default_fade() -> f32 {
    0.18
}
#[derive(Debug, Clone)]
pub(crate) struct PlayingActor {
    machine: AnimatorStateMachine,
    player: BlendPlayer,
    fade: f32,
}
pub(crate) fn bind(scene: &Scene) -> Result<BTreeMap<u64, PlayingActor>> {
    if scene.play_animators.is_empty() {
        return Ok(BTreeMap::new());
    }
    let mut result = BTreeMap::new();
    let mut claimed = BTreeSet::new();
    let mut kids: BTreeMap<u64, Vec<u64>> = BTreeMap::new();
    let ids: BTreeSet<_> = scene.entities.iter().map(|e| e.id).collect();
    for e in &scene.entities {
        if let Some(p) = e.parent_id {
            kids.entry(p).or_default().push(e.id);
        }
    }
    for a in &scene.play_animators {
        ensure!(
            ids.contains(&a.actor),
            "missing animation actor {}",
            a.actor
        );
        ensure!(
            a.fade_seconds.is_finite() && a.fade_seconds >= 0.,
            "invalid fade for {}",
            a.actor
        );
        ensure!(
            a.machine
                .transitions
                .iter()
                .all(|t| a.clips.contains_key(&t.from) && a.clips.contains_key(&t.to)),
            "unbound animation transition on actor {}",
            a.actor
        );
        let mut subtree = BTreeSet::new();
        let mut stack = vec![a.actor];
        while let Some(n) = stack.pop() {
            if subtree.insert(n)
                && let Some(ch) = kids.get(&n)
            {
                stack.extend(ch);
            }
        }
        let mut tracks = BTreeSet::new();
        for clip in a.clips.values() {
            for (id, channel) in clip
                .position_tracks
                .iter()
                .filter(|t| !t.keyframes.is_empty())
                .map(|t| (t.entity_id, 0))
                .chain(
                    clip.rotation_tracks
                        .iter()
                        .filter(|t| !t.keyframes.is_empty())
                        .map(|t| (t.entity_id, 1)),
                )
                .chain(
                    clip.scale_tracks
                        .iter()
                        .filter(|t| !t.keyframes.is_empty())
                        .map(|t| (t.entity_id, 2)),
                )
            {
                if subtree.contains(&id) {
                    tracks.insert((id, channel));
                }
            }
        }
        ensure!(
            tracks.iter().all(|v| claimed.insert(*v)),
            "actors compete for an animation channel"
        );
        let p = BlendPlayer::new(
            &a.machine.current_state,
            a.clips.clone(),
            entity_rest(&scene.entities).filter(|(id, _)| subtree.contains(id)),
        )?;
        ensure!(
            result
                .insert(
                    a.actor,
                    PlayingActor {
                        machine: a.machine.clone(),
                        player: p,
                        fade: a.fade_seconds
                    }
                )
                .is_none(),
            "duplicate animation actor {}",
            a.actor
        );
    }
    Ok(result)
}
impl Scene {
    pub fn validate_animators(&self) -> Result<()> {
        bind(self).map(|_| ())
    }
}
impl PlayingActor {
    pub(crate) fn tick(&mut self, dt: f32, out: &mut [Entity]) {
        self.machine.tick();
        if self
            .player
            .crossfade_to(&self.machine.current_state, self.fade)
            .is_ok()
        {
            self.player.advance(dt);
            self.player.pose().timeline().apply_to_entities(out);
        }
    }
}
impl PlaySession {
    pub fn actor_animation_pose(&self, actor: u64) -> Option<&BlendPose> {
        self.runtime_actors.get(&actor).map(|a| a.player.pose())
    }
    pub fn actor_animation_state(&self, actor: u64) -> Option<&str> {
        self.runtime_actors.get(&actor).map(|a| a.player.state())
    }
    pub fn set_animation_float(
        &mut self,
        actor: u64,
        param: impl Into<String>,
        value: f32,
    ) -> Result<()> {
        ensure!(value.is_finite(), "non-finite animator parameter");
        self.runtime_actors
            .get_mut(&actor)
            .context("unknown animation actor")?
            .machine
            .set_float(param, value);
        Ok(())
    }
    pub fn set_animation_bool(
        &mut self,
        actor: u64,
        param: impl Into<String>,
        value: bool,
    ) -> Result<()> {
        self.runtime_actors
            .get_mut(&actor)
            .context("unknown animation actor")?
            .machine
            .set_bool(param, value);
        Ok(())
    }
}
