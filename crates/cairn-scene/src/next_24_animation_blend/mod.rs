//! Mix local TRS before hierarchy evaluation. The single-key output is itself a
//! Timeline, so scene playback and skinning consume exactly the same pose.
use crate::{Entity, Timeline, scene_graph_eval::Transform};
use anyhow::{Context, Result, ensure};
use cairn_components::comp_animator::AnimatorLayer;
use glam::{EulerRot, Quat};
use std::collections::BTreeMap;

mod pose;
pub use pose::BlendPose;

/// Optional compute pass, independent of the main and shadow shaders.
pub const SKIN_WGSL: &str = include_str!("skin.wgsl");

/// Capture once before Play. For a rig, prefer its original local rest transforms.
pub fn entity_rest(entities: &[Entity]) -> impl Iterator<Item = (u64, Transform)> + '_ {
    entities.iter().map(|e| {
        let r = e.rotation_deg;
        let q = Quat::from_euler(
            EulerRot::YXZ,
            r.y.to_radians(),
            r.x.to_radians(),
            r.z.to_radians(),
        );
        (e.id, Transform::from_trs(e.position, q, e.scale))
    })
}

/// One runtime instance per actor. Use the current state of the existing
/// AnimatorStateMachine as the requested state after its gameplay tick.
#[derive(Debug, Clone)]
pub struct BlendPlayer {
    clips: BTreeMap<String, Timeline>,
    layer: AnimatorLayer,
    pose: BlendPose,
    // Interruptions freeze just the visible pose, never a chain of previous fades.
    frozen: Option<BlendPose>,
}

impl BlendPlayer {
    /// Takes ownership of runtime copies. The initial clip starts at its authored
    /// time. Entering another state starts it at zero. Playback is driven by advance.
    /// Only the supplied node IDs are bound. Omit unrelated scene nodes freely.
    pub fn new<S: Into<String>>(
        initial: &str,
        clips: impl IntoIterator<Item = (S, Timeline)>,
        rest: impl IntoIterator<Item = (u64, Transform)>,
    ) -> Result<Self> {
        let mut states = BTreeMap::new();
        for (name, mut clip) in clips {
            let name = name.into();
            ensure!(!name.is_empty(), "empty animation state");
            clip.validate()
                .map_err(anyhow::Error::msg)
                .with_context(|| format!("invalid clip for {name}"))?;
            clip.playing = true;
            ensure!(
                states.insert(name, clip).is_none(),
                "duplicate animation state"
            );
        }
        ensure!(
            states.contains_key(initial),
            "unknown initial state {initial}"
        );
        let pose = BlendPose::bind(&mut states, rest)?;
        let mut player = Self {
            clips: states,
            layer: AnimatorLayer {
                current_state: initial.to_owned(),
                ..AnimatorLayer::default()
            },
            pose,
            frozen: None,
        };
        player.evaluate();
        Ok(player)
    }

    /// The requested state, including during a fade.
    pub fn state(&self) -> &str {
        self.layer
            .target_state
            .as_deref()
            .unwrap_or(&self.layer.current_state)
    }

    /// Current time on the requested clip, after looping or end clamping.
    pub fn state_time(&self) -> f32 {
        self.clips[self.state()].current_time
    }

    /// Normalized contribution of the requested state, or 1 outside a fade.
    pub fn weight(&self) -> f32 {
        self.layer.crossfade_progress()
    }

    pub fn pose(&self) -> &BlendPose {
        &self.pose
    }

    /// Idempotent when driven every frame. A duration of zero switches immediately.
    /// An interrupted fade starts at the last displayed composite, even on reversal.
    pub fn crossfade_to(&mut self, state: &str, seconds: f32) -> Result<()> {
        ensure!(
            seconds.is_finite() && seconds >= 0.,
            "invalid fade duration"
        );
        if state == self.state() {
            return Ok(());
        }
        let target = self
            .clips
            .get_mut(state)
            .with_context(|| format!("unknown animation state {state}"))?;
        target.current_time = 0.;
        target.playing = true;
        self.frozen = (seconds > 0. && self.layer.is_crossfading()).then(|| self.pose.clone());
        self.layer.crossfade_to(state, seconds);
        if seconds == 0. {
            self.evaluate();
        }
        Ok(())
    }

    /// Tick once before physics. Source and destination keep independent loop/end
    /// behavior, including when a single step crosses the end of the transition.
    pub fn advance(&mut self, dt: f32) {
        if !dt.is_finite() || dt <= 0. {
            return;
        }
        if self.frozen.is_none() {
            self.clips
                .get_mut(&self.layer.current_state)
                .unwrap()
                .advance(dt);
        }
        if let Some(target) = &self.layer.target_state {
            self.clips.get_mut(target).unwrap().advance(dt);
        }
        self.layer.advance(dt, 1.);
        if !self.layer.is_crossfading() {
            self.frozen = None;
        }
        self.evaluate();
    }

    fn evaluate(&mut self) {
        let source = self
            .frozen
            .as_ref()
            .map(BlendPose::timeline)
            .unwrap_or(&self.clips[&self.layer.current_state]);
        let target = &self.clips[self.state()];
        self.pose.mix(
            (source, source.current_time),
            (target, target.current_time),
            self.weight(),
        );
    }

    /// Absolute editor/scrub sample. Times clamp as in SkinSampler::sample_at.
    /// Finite weights are clamped to [0, 1]. Does not change the playing instance.
    pub fn sample_pair(
        &self,
        from: (&str, f32),
        to: (&str, f32),
        weight: f32,
    ) -> Result<BlendPose> {
        ensure!(weight.is_finite(), "invalid mix weight");
        let lookup = |(state, t): (&str, f32)| -> Result<(&Timeline, f32)> {
            ensure!(t.is_finite(), "invalid clip time");
            let clip = self
                .clips
                .get(state)
                .with_context(|| format!("unknown animation state {state}"))?;
            Ok((clip, t.clamp(0., clip.duration)))
        };
        let a = lookup(from)?;
        let b = lookup(to)?;
        let mut pose = self.pose.clone();
        pose.mix(a, b, weight.clamp(0., 1.));
        Ok(pose)
    }
}

#[cfg(test)]
mod tests;
