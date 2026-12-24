//! Render-frame cache for the authored Scene (publicly mutable entity fields).
//! Reuse the SceneGraphEvaluator's stable-ID topology and world matrices; never
//! rely on edit callbacks, a scene revision counter, or a stale transform cache.
use super::{EvalStats, NodeId, SceneGraphEvaluator, SceneNode, Transform};
use crate::scene::{Entity, Scene};
use anyhow::{Result, ensure};
use glam::{EulerRot, Mat4, Quat, Vec3};
use std::collections::BTreeMap;

#[derive(Clone, Copy)]
struct Input {
    id: u64,
    parent: Option<u64>,
    pose: [Vec3; 3],
    visible: bool,
}
impl Input {
    fn new(e: &Entity) -> Self {
        Self {
            id: e.id,
            parent: e.parent_id,
            pose: [e.position, e.rotation_deg, e.scale],
            visible: e.visible,
        }
    }
    fn transform(&self) -> Transform {
        let [pos, angle, scale] = self.pose;
        Transform::from_trs(
            pos,
            Quat::from_euler(
                EulerRot::YXZ,
                angle.y.to_radians(),
                angle.x.to_radians(),
                angle.z.to_radians(),
            ),
            scale,
        )
    }
}

/// Nonserialized render cache. Call refresh before reading a snapshot; an error
/// means the caller must use a fallback or reject the malformed hierarchy.
#[derive(Default)]
pub struct SceneFrameCache {
    graph: SceneGraphEvaluator,
    inputs: Vec<Input>,
    visible: BTreeMap<u64, bool>,
}
impl SceneFrameCache {
    pub fn refresh(&mut self, scene: &Scene) -> Result<EvalStats> {
        // Scene.entities is public; compare authored inputs, including hierarchy
        // changes made by Undo, scripts, deserialization or a direct edit.
        ensure!(
            scene.entities.iter().all(|e| e.position.is_finite()
                && e.rotation_deg.is_finite()
                && e.scale.is_finite()),
            "non-finite scene transform"
        );
        let same_topology = self.inputs.len() == scene.entities.len()
            && self
                .inputs
                .iter()
                .zip(&scene.entities)
                .all(|(old, e)| old.id == e.id && old.parent == e.parent_id);
        if !same_topology {
            let (fresh, stats) = Self::build(scene)?;
            *self = fresh;
            return Ok(stats);
        }
        let mut pose_dirty = false;
        let mut vis_dirty = false;
        for (old, e) in self.inputs.iter_mut().zip(&scene.entities) {
            let next = Input::new(e);
            if old.pose != next.pose {
                let node = self.graph.nodes.get_mut(&e.id).expect("same topology");
                node.local_transform = next.transform();
                node.local_matrix = e.model_matrix(); // Match Entity exactly.
                node.local_dirty = false;
                node.world_dirty = true;
                node.world_trs_dirty = true;
                pose_dirty = true;
            }
            vis_dirty |= old.visible != next.visible;
            *old = next;
        }
        let stats = if pose_dirty {
            // Propagate in one topological pass: avoid visiting an entire
            // subtree once per changed ancestor when animation touches many.
            for id in &self.graph.topo_order {
                let parent_dirty = self.graph.nodes[&id.0]
                    .parent
                    .is_some_and(|p| self.graph.nodes[&p.0].world_dirty);
                if parent_dirty {
                    let n = self.graph.nodes.get_mut(&id.0).expect("validated topology");
                    n.world_dirty = true;
                    n.world_trs_dirty = true;
                }
            }
            self.graph.evaluate()?
        } else {
            EvalStats {
                nodes_total: self.inputs.len(),
                ..Default::default()
            }
        };
        if vis_dirty {
            self.rebuild_visibility();
        }
        Ok(stats)
    }
    fn build(scene: &Scene) -> Result<(Self, EvalStats)> {
        let mut fresh = Self::default();
        for e in &scene.entities {
            let input = Input::new(e);
            let mut n = SceneNode::new(
                NodeId(input.id),
                String::new(),
                input.parent.map(NodeId),
                input.transform(),
            );
            n.local_matrix = e.model_matrix(); // identical matrix, including zero/negative scale
            ensure!(
                fresh.graph.nodes.insert(input.id, n).is_none(),
                "duplicate scene entity {}",
                input.id
            );
            fresh.inputs.push(input);
            fresh.graph.next_id = fresh.graph.next_id.max(
                input
                    .id
                    .checked_add(1)
                    .ok_or_else(|| anyhow::anyhow!("entity ID exhausted"))?,
            );
        }
        // Fill the existing evaluator's child lists and let its topology
        // construction validate missing parents / cycles before publication.
        for input in &fresh.inputs {
            if let Some(parent) = input.parent {
                let node = fresh
                    .graph
                    .nodes
                    .get_mut(&parent)
                    .ok_or(super::SceneGraphError::ParentNotFound(NodeId(parent)))?;
                node.children.push(NodeId(input.id));
            }
        }
        fresh.graph.topo_dirty = true;
        let stats = fresh.graph.evaluate()?;
        fresh.rebuild_visibility();
        Ok((fresh, stats))
    }
    fn rebuild_visibility(&mut self) {
        self.visible.clear();
        for input in &self.inputs {
            self.visible.insert(input.id, input.visible);
        }
        for id in &self.graph.topo_order {
            let inherited = self.graph.nodes[&id.0]
                .parent
                .is_none_or(|p| self.visible[&p.0]);
            *self.visible.get_mut(&id.0).expect("validated topology") &= inherited;
        }
    }
    pub fn world_matrix(&self, id: u64) -> Option<Mat4> {
        self.graph.world_matrix(NodeId(id))
    }
    pub fn is_visible(&self, id: u64) -> Option<bool> {
        self.visible.get(&id).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::MeshKind;

    fn chain(n: usize, group: u64) -> Scene {
        let mut s = Scene::default_demo();
        s.entities.clear();
        for id in 1..=n as u64 {
            let mut e = Entity::new(id, "node", Vec3::X, MeshKind::Cube);
            if (id - 1) % group != 0 {
                e.parent_id = Some(id - 1);
            }
            s.entities.push(e);
        }
        s
    }
    #[test]
    fn deep_128_nodes_edits_and_visibility() {
        let mut s = chain(128, 128);
        s.entities[0].visible = false;
        // Child can be stored before its parent (e.g. after hierarchy edits).
        s.entities.reverse();
        let mut cache = SceneFrameCache::default();
        let cold = cache.refresh(&s).unwrap();
        assert_eq!(cold.matrices_recomputed, 128);
        assert!(cold.topo_rebuilt);
        assert_eq!(cache.world_matrix(128).unwrap().w_axis.x, 128.);
        assert_eq!(cache.is_visible(128), Some(false));
        let unchanged = cache.refresh(&s).unwrap();
        assert_eq!(unchanged.matrices_recomputed, 0);
        assert!(!unchanged.topo_rebuilt);
        s.entities[127].visible = true;
        s.entities[127].position.x = 5.;
        let dirty = cache.refresh(&s).unwrap();
        assert_eq!(dirty.matrices_recomputed, 128);
        assert!(!dirty.topo_rebuilt);
        assert_eq!(cache.world_matrix(128).unwrap().w_axis.x, 132.);
        assert_eq!(cache.is_visible(128), Some(true));
        s.entities[0].position.y = 2.;
        assert_eq!(cache.refresh(&s).unwrap().matrices_recomputed, 1);
        assert_eq!(cache.world_matrix(128).unwrap().w_axis.y, 2.);
        s.entities[0].parent_id = Some(1);
        assert!(cache.refresh(&s).unwrap().topo_rebuilt);
        assert_eq!(cache.world_matrix(128).unwrap().w_axis.x, 6.);
        assert_eq!(s.delete_entity_recursive(128), 1);
        assert!(cache.refresh(&s).unwrap().topo_rebuilt);
        assert!(cache.world_matrix(128).is_none());
    }
    #[test]
    fn short_hierarchy_matches_exact_world_matrices_and_rejects_bad_shapes() {
        let mut s = chain(100, 5);
        for (i, e) in s.entities.iter_mut().enumerate() {
            e.rotation_deg = Vec3::new(i as f32, 2. * i as f32, 3.);
            e.scale = Vec3::new(0.7, -1., 1.4);
            e.visible = i % 7 != 0;
        }
        let mut cache = SceneFrameCache::default();
        cache.refresh(&s).unwrap();
        for e in &s.entities {
            assert_eq!(cache.world_matrix(e.id), Some(s.world_matrix(e.id)));
            assert_eq!(cache.is_visible(e.id), Some(s.is_effectively_visible(e.id)));
        }
        s.entities[0].parent_id = Some(2); // cycle
        assert!(cache.refresh(&s).is_err());
        s.entities[0].parent_id = None;
        s.entities[1].id = s.entities[0].id; // duplicate
        assert!(cache.refresh(&s).is_err());
        s.entities[1].id = 2;
        cache.refresh(&s).unwrap();
    }
    #[test]
    #[ignore = "explicit CPU benchmark; no GPU or external assets"]
    fn benchmark_frame_cache() {
        use std::{hint::black_box, time::Instant};
        for n in [1000usize, 10000, 50000] {
            let s = chain(n, 16);
            let mut cache = SceneFrameCache::default();
            let start = Instant::now();
            let cold = cache.refresh(&s).unwrap();
            let cold_time = start.elapsed();
            let start = Instant::now();
            let warm = cache.refresh(&s).unwrap();
            let warm_time = start.elapsed();
            let start = Instant::now();
            for e in &s.entities {
                black_box((cache.world_matrix(e.id), cache.is_visible(e.id)));
            }
            let cached_lookup = start.elapsed();
            // The old O(n^2) baseline is sampled evenly to avoid minutes
            // of user CPU time. Explicitly report sample size and no FPS guess.
            let sampled = 128usize.min(n);
            let start = Instant::now();
            for i in 0..sampled {
                let id = s.entities[i * n / sampled].id;
                black_box((s.world_matrix(id), s.is_effectively_visible(id)));
            }
            let old_sample = start.elapsed();
            assert_eq!(cold.matrices_recomputed, n);
            assert_eq!(warm.matrices_recomputed, 0);
            println!(
                "{n} entities: cold {:?}, unchanged refresh {:?}, all cached lookup {:?}, prior lookup {sampled} samples {:?}",
                cold_time, warm_time, cached_lookup, old_sample
            );
        }
    }
}
