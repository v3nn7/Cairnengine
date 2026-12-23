//! Weighted, ordered animation layers. Mount as a child of `skeleton` (see README.md).
//! All blending happens before parent multiplication, in rig node order.
use super::{Skeleton, SkinSampler};
use crate::scene_graph_eval::Transform;
use anyhow::{Context, Result, ensure};
use cairn_components::comp_animator::AnimatorLayer;
use glam::{Quat, Vec3};
use std::ptr;

mod gpu;
pub use gpu::{COMPOSE_WGSL, GpuLayers};

#[cfg(test)]
mod tests;

/// Dense weights in the compiled rig's node order, including helper nodes.
/// Build once and keep with the rig. An excluded child still inherits its parent.
#[derive(Clone)]
pub struct BoneMask<'a> {
    rig: &'a Skeleton,
    weights: Vec<f32>,
}

fn unit(value: f32) -> Result<f32> {
    ensure!(value.is_finite(), "non-finite animation weight");
    Ok(value.clamp(0., 1.))
}

fn index(rig: &Skeleton, id: u64) -> Result<usize> {
    rig.index
        .get(&id)
        .copied()
        .with_context(|| format!("unknown rig node {id}"))
}

impl<'a> BoneMask<'a> {
    pub fn new(rig: &'a Skeleton, default: f32) -> Result<Self> {
        Ok(Self {
            rig,
            weights: vec![unit(default)?; rig.nodes.len()],
        })
    }

    pub fn weight(&self, node: u64) -> Result<f32> {
        Ok(self.weights[index(self.rig, node)?])
    }

    /// Change this node only. Later edits replace earlier weights.
    pub fn set(&mut self, node: u64, weight: f32) -> Result<()> {
        self.weights[index(self.rig, node)?] = unit(weight)?;
        Ok(())
    }

    /// Includes the root and all descendants, even across non-joint nodes.
    pub fn set_branch(&mut self, root: u64, weight: f32) -> Result<()> {
        let root = index(self.rig, root)?;
        let weight = unit(weight)?;
        let mut selected = vec![false; self.weights.len()];
        for &i in &self.rig.traversal {
            selected[i] = i == root || self.rig.parents[i].is_some_and(|p| selected[p]);
            if selected[i] {
                self.weights[i] = weight;
            }
        }
        Ok(())
    }
}

/// Read-only view of a validated and pre-bound clip. Time is absolute, in seconds.
#[derive(Clone, Copy)]
pub struct Sample<'a> {
    sampler: &'a SkinSampler<'a>,
    time: f32,
}

impl<'a> Sample<'a> {
    /// Clamp like SkinSampler::sample_at, including the exact last key.
    pub fn at(sampler: &'a SkinSampler<'a>, seconds: f32) -> Result<Self> {
        ensure!(seconds.is_finite(), "invalid layer sample time");
        Ok(Self {
            sampler,
            time: seconds.clamp(0., sampler.clip.duration),
        })
    }
}

#[derive(Clone, Copy)]
pub enum Blend<'a> {
    Override,
    /// Difference from the rig's bind/rest TRS.
    AdditiveRest,
    /// Difference from a specific frame. Absent reference channels use rest.
    Additive(Sample<'a>),
}

/// A frame of a layer. Missing source channels always preserve the input.
#[derive(Clone, Copy)]
pub struct Layer<'a> {
    pub sample: Sample<'a>,
    pub blend: Blend<'a>,
    pub weight: f32,
    pub mask: Option<&'a BoneMask<'a>>,
}

impl<'a> Layer<'a> {
    /// The caller resolves current_state and advances the animator once per tick.
    /// Here looping includes reversed playback. Use Sample::at for scrubbing.
    pub fn from_animator(
        state: &AnimatorLayer,
        sampler: &'a SkinSampler<'a>,
        mask: Option<&'a BoneMask<'a>>,
    ) -> Result<Self> {
        let t = if sampler.clip.looping {
            state.state_time.rem_euclid(sampler.clip.duration)
        } else {
            state.state_time
        };
        Ok(Self {
            sample: Sample::at(sampler, t)?,
            blend: if state.additive {
                Blend::AdditiveRest
            } else {
                Blend::Override
            },
            weight: unit(state.weight)?,
            mask,
        })
    }

    // A single sampling path feeds the CPU mixer and the optional GPU kernel.
    fn operation(&self, i: usize, rest: Transform) -> Result<Option<Operation>> {
        let weight = self.weight.clamp(0., 1.) * self.mask.map_or(1., |m| m.weights[i]);
        if weight == 0. {
            return Ok(None);
        }
        let channels = self.sample.sampler.channels[i];
        let t = self.sample.time;
        let mut value = Transform::IDENTITY;
        let mut weights = Vec3::ZERO;
        if let Some(v) = channels.position.and_then(|c| c.sample(t)) {
            value.translation = v;
            weights.x = weight;
        }
        if let Some(q) = channels.rotation.and_then(|c| c.sample(t)) {
            value.rotation = q;
            weights.y = weight;
        }
        if let Some(s) = channels.scale.and_then(|c| c.sample(t)) {
            value.scale = s;
            weights.z = weight;
        }
        if weights == Vec3::ZERO {
            return Ok(None);
        }

        let additive = !matches!(self.blend, Blend::Override);
        if additive {
            let reference = match self.blend {
                Blend::Additive(sample) => Some((sample.sampler.channels[i], sample.time)),
                _ => None,
            };
            if weights.x > 0. {
                let origin = reference
                    .and_then(|(c, t)| c.position?.sample(t))
                    .unwrap_or(rest.translation);
                value.translation -= origin;
            }
            if weights.y > 0. {
                let origin = reference
                    .and_then(|(c, t)| c.rotation?.sample(t))
                    .unwrap_or(rest.rotation);
                value.rotation = (origin.normalize().conjugate() * value.rotation).normalize();
            }
            if weights.z > 0. {
                let origin = reference
                    .and_then(|(c, t)| c.scale?.sample(t))
                    .unwrap_or(rest.scale);
                // Unchanged zero axes are neutral. A changed zero axis has no ratio.
                for axis in 0..3 {
                    value.scale[axis] = if value.scale[axis] == origin[axis] {
                        1.
                    } else {
                        ensure!(origin[axis] != 0., "zero reference scale on axis {axis}");
                        value.scale[axis] / origin[axis]
                    };
                }
            }
        }
        validate(value)?;
        Ok(Some(Operation {
            value,
            weights,
            additive,
        }))
    }
}

fn validate(tr: Transform) -> Result<()> {
    let len = tr.rotation.length_squared();
    ensure!(
        tr.translation.is_finite() && tr.scale.is_finite() && len.is_finite() && len > 1e-12,
        "invalid local layer transform"
    );
    Ok(())
}

struct Operation {
    value: Transform,
    weights: Vec3,
    additive: bool,
}

impl Operation {
    fn apply(self, tr: &mut Transform) {
        let v = self.value;
        let w = self.weights;
        if w.x > 0. {
            tr.translation = if self.additive {
                tr.translation + v.translation * w.x
            } else {
                tr.translation.lerp(v.translation, w.x)
            };
        }
        if w.y > 0. {
            let q = tr.rotation.normalize();
            // glam's slerp takes the shorter arc; postmultiply a bone-local delta.
            tr.rotation = if self.additive {
                q * Quat::IDENTITY.slerp(v.rotation, w.y)
            } else {
                q.slerp(v.rotation, w.y)
            }
            .normalize();
        }
        if w.z > 0. {
            tr.scale = if self.additive {
                tr.scale * Vec3::ONE.lerp(v.scale, w.z)
            } else {
                tr.scale.lerp(v.scale, w.z)
            };
        }
    }
}

/// Validate one frame's bottom-to-top stack once. No allocations during evaluation
/// when the caller reuses the local output buffer.
pub struct LayerStack<'a> {
    rig: &'a Skeleton,
    layers: &'a [Layer<'a>],
}

impl<'a> LayerStack<'a> {
    pub fn new(rig: &'a Skeleton, layers: &'a [Layer<'a>]) -> Result<Self> {
        for layer in layers {
            ensure!(
                ptr::eq(layer.sample.sampler.rig, rig),
                "layer belongs to a different rig"
            );
            ensure!(layer.weight.is_finite(), "non-finite layer weight");
            if let Some(mask) = layer.mask {
                ensure!(ptr::eq(mask.rig, rig), "mask belongs to a different rig");
            }
            if let Blend::Additive(reference) = layer.blend {
                ensure!(
                    ptr::eq(reference.sampler.rig, rig),
                    "reference belongs to a different rig"
                );
            }
        }
        Ok(Self { rig, layers })
    }

    /// Blend over an externally sampled local TRS, identified by rig node ID.
    pub fn compose_node(&self, node: u64, base: Transform) -> Result<Transform> {
        self.compose_index(index(self.rig, node)?, base)
    }

    /// Compose a whole pose starting at rest. Include the base clip as the
    /// first override. On error the output is cleared, so no partial pose escapes.
    pub fn compose_locals(&self, out: &mut Vec<Transform>) -> Result<()> {
        out.clear();
        out.reserve(self.rig.nodes.len());
        for (i, node) in self.rig.nodes.iter().enumerate() {
            match self.compose_index(i, node.rest) {
                Ok(tr) => out.push(tr),
                Err(error) => {
                    out.clear();
                    return Err(error);
                }
            }
        }
        Ok(())
    }

    /// Fast path for the existing sampler loop, which already knows the index.
    pub(super) fn compose_index(&self, i: usize, mut base: Transform) -> Result<Transform> {
        let node = &self.rig.nodes[i];
        validate(base)?;
        for (slot, layer) in self.layers.iter().enumerate() {
            if let Some(op) = layer
                .operation(i, node.rest)
                .with_context(|| format!("layer {slot} on node {}", node.id))?
            {
                op.apply(&mut base);
                validate(base).with_context(|| format!("layer {slot} on node {}", node.id))?;
            }
        }
        Ok(base)
    }
}
