//! CPU animation of a skin. Independent of file format, ECS, and graphics backend.
use crate::{RotationTrack, Timeline, Vec3Track, scene_graph_eval::Transform};
use anyhow::{Context, Result, bail, ensure};
use glam::Mat4;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
#[path = "next_25_limb_ik/skin.rs"]
pub mod next_25_limb_ik;
#[path = "next_26_animation_layers/mod.rs"]
pub mod next_26_animation_layers;

/// A node in rig space. Include non-joint ancestors and the node bearing the mesh.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RigNode {
    pub id: u64,
    pub parent: Option<u64>,
    pub rest: Transform,
}
/// Ordered exactly as vertex joint indices expect. Identity is the glTF default.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkinJoint {
    pub node: u64,
    pub inverse_bind: Mat4,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkeletonAsset {
    pub mesh_node: u64,
    pub nodes: Vec<RigNode>,
    pub joints: Vec<SkinJoint>,
}
/// Validated, immutable topology. Joint order and traversal order are independent.
#[derive(Debug)]
pub struct Skeleton {
    nodes: Vec<RigNode>,
    index: HashMap<u64, usize>,
    parents: Vec<Option<usize>>,
    traversal: Vec<usize>,
    mesh: usize,
    joints: Vec<(usize, Mat4)>,
}

pub(crate) fn affine(m: Mat4) -> bool {
    m.is_finite()
        && m.x_axis.w.abs() <= 1e-6
        && m.y_axis.w.abs() <= 1e-6
        && m.z_axis.w.abs() <= 1e-6
        && (m.w_axis.w - 1.).abs() <= 1e-6
}
impl SkeletonAsset {
    /// Compile once after decoding. Supports unsorted source nodes and multiple roots.
    pub fn compile(self) -> Result<Skeleton> {
        ensure!(!self.joints.is_empty(), "skin has no joints");
        let mut index = HashMap::with_capacity(self.nodes.len());
        for (i, n) in self.nodes.iter().enumerate() {
            ensure!(
                index.insert(n.id, i).is_none(),
                "duplicate rig node {}",
                n.id
            );
            let r = n.rest;
            let len = r.rotation.length_squared();
            ensure!(
                r.translation.is_finite() && len.is_finite() && len > 1e-12 && r.scale.is_finite(),
                "invalid rest transform for node {}",
                n.id
            );
        }
        let mesh = *index
            .get(&self.mesh_node)
            .context("mesh node is absent from rig")?;
        let parents = self
            .nodes
            .iter()
            .map(|n| {
                n.parent
                    .map(|p| {
                        index
                            .get(&p)
                            .copied()
                            .with_context(|| format!("unknown parent {p} for node {}", n.id))
                    })
                    .transpose()
            })
            .collect::<Result<Vec<_>>>()?;
        let mut children = vec![Vec::new(); self.nodes.len()];
        let mut pending = VecDeque::new();
        for (i, p) in parents.iter().enumerate() {
            if let Some(p) = p {
                children[*p].push(i);
            } else {
                pending.push_back(i);
            }
        }
        let mut traversal = Vec::with_capacity(self.nodes.len());
        while let Some(i) = pending.pop_front() {
            traversal.push(i);
            pending.extend(children[i].iter().copied());
        }
        ensure!(
            traversal.len() == self.nodes.len(),
            "cycle in rig node hierarchy"
        );
        let mut seen = HashSet::new();
        let mut joints = Vec::with_capacity(self.joints.len());
        for j in self.joints {
            ensure!(seen.insert(j.node), "duplicate joint {}", j.node);
            ensure!(
                affine(j.inverse_bind),
                "invalid inverse-bind matrix on joint {}",
                j.node
            );
            joints.push((
                *index.get(&j.node).context("joint node absent from rig")?,
                j.inverse_bind,
            ));
        }
        Ok(Skeleton {
            nodes: self.nodes,
            index,
            parents,
            traversal,
            mesh,
            joints,
        })
    }
}

/// Binds track IDs once. Unrelated scene tracks are ignored, as one clip can drive many skins.
/// Pose buffers are owned by the instance and reused between frames.
pub struct SkinSampler<'a> {
    rig: &'a Skeleton,
    clip: &'a Timeline,
    channels: Vec<Channels<'a>>,
    globals: Vec<Mat4>,
    palette: Vec<Mat4>,
    sampled_mesh_world: Mat4,
}
#[derive(Clone, Copy, Default)]
struct Channels<'a> {
    position: Option<&'a Vec3Track>,
    rotation: Option<&'a RotationTrack>,
    scale: Option<&'a Vec3Track>,
}
impl Skeleton {
    pub fn bind_clip<'a>(&'a self, clip: &'a Timeline) -> Result<SkinSampler<'a>> {
        clip.validate().map_err(anyhow::Error::msg)?;
        let mut channels = vec![Channels::default(); self.nodes.len()];
        for track in &clip.position_tracks {
            if let Some(&i) = self.index.get(&track.entity_id) {
                channels[i].position = Some(track)
            }
        }
        for track in &clip.rotation_tracks {
            if let Some(&i) = self.index.get(&track.entity_id) {
                channels[i].rotation = Some(track)
            }
        }
        for track in &clip.scale_tracks {
            if let Some(&i) = self.index.get(&track.entity_id) {
                channels[i].scale = Some(track)
            }
        }
        Ok(SkinSampler {
            rig: self,
            clip,
            channels,
            globals: vec![Mat4::IDENTITY; self.nodes.len()],
            palette: vec![Mat4::IDENTITY; self.joints.len()],
            sampled_mesh_world: Mat4::IDENTITY,
        })
    }
    pub fn joint_count(&self) -> usize {
        self.joints.len()
    }
}
impl SkinSampler<'_> {
    /// Model-space transform of the mesh node, including animated ancestors.
    /// Identity before the first successful sample; errors do not publish partial transforms.
    pub fn sampled_mesh_world(&self) -> Mat4 {
        self.sampled_mesh_world
    }

    /// Sample at an explicit time in seconds, clamped to the clip. Loop timing belongs to Timeline.
    /// Returns mesh-local matrices: inverse(mesh_global) * joint_global * inverse_bind.
    pub fn sample_at(&mut self, time: f32) -> Result<&[Mat4]> {
        self.sample_layered_ik_at(time, &[], &[])
    }
    pub fn sample_layered_at(
        &mut self,
        time: f32,
        layers: &[next_26_animation_layers::Layer<'_>],
    ) -> Result<&[Mat4]> {
        self.sample_layered_ik_at(time, layers, &[])
    }
    /// One authoritative pose: local clip and masked overlays, then FK, then ordered limb goals.
    pub fn sample_layered_ik_at(
        &mut self,
        time: f32,
        layers: &[next_26_animation_layers::Layer<'_>],
        goals: &[next_25_limb_ik::LimbGoal<'_>],
    ) -> Result<&[Mat4]> {
        ensure!(time.is_finite(), "invalid clip time");
        let stack = next_26_animation_layers::LayerStack::new(self.rig, layers)?;
        let t = time.clamp(0., self.clip.duration);
        for &i in &self.rig.traversal {
            let mut tr = self.rig.nodes[i].rest;
            let c = self.channels[i];
            if let Some(v) = c.position.and_then(|track| track.sample(t)) {
                tr.translation = v;
            }
            if let Some(q) = c.rotation.and_then(|track| track.sample(t)) {
                tr.rotation = q;
            }
            if let Some(v) = c.scale.and_then(|track| track.sample(t)) {
                tr.scale = v;
            }
            if !layers.is_empty() {
                tr = stack.compose_index(i, tr)?;
            }
            let local = tr.to_matrix();
            self.globals[i] = self.rig.parents[i].map_or(local, |p| self.globals[p] * local);
            ensure!(
                self.globals[i].is_finite(),
                "non-finite global transform on node {}",
                self.rig.nodes[i].id
            );
        }
        self.apply_limb_goals(goals)?;
        let mesh = self.globals[self.rig.mesh];
        let d = mesh.determinant();
        if !d.is_finite() || d == 0. {
            bail!("mesh transform is not invertible");
        }
        let mesh_inv = mesh.inverse();
        ensure!(mesh_inv.is_finite(), "non-finite inverse mesh transform");
        for (out, &(i, bind)) in self.palette.iter_mut().zip(&self.rig.joints) {
            *out = mesh_inv * self.globals[i] * bind;
            ensure!(
                out.is_finite(),
                "non-finite skin matrix on joint {}",
                self.rig.nodes[i].id
            );
        }
        self.sampled_mesh_world = mesh;
        Ok(&self.palette)
    }
}
