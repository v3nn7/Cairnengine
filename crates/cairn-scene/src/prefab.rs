//! Reusable entity subtree `Prefab` assets and serializable `ScenePatch` delta operations.

use crate::scene::{Entity, Scene};
use anyhow::{Context, Result};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

/// Reusable hierarchy snapshot capturing a root entity and all its descendants.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Prefab {
    pub name: String,
    pub root_id: u64,
    pub entities: Vec<Entity>,
}

impl Prefab {
    /// Captures `root_id` and its entire child subtree from `scene`.
    pub fn from_scene(scene: &Scene, root_id: u64, name: impl Into<String>) -> Option<Self> {
        if !scene.entities.iter().any(|e| e.id == root_id) {
            return None;
        }
        let mut ids = vec![root_id];
        let mut i = 0;
        while i < ids.len() {
            let cur = ids[i];
            i += 1;
            for ent in &scene.entities {
                if ent.parent_id == Some(cur) && !ids.contains(&ent.id) {
                    ids.push(ent.id);
                }
            }
        }
        let entities: Vec<Entity> = scene
            .entities
            .iter()
            .filter(|e| ids.contains(&e.id))
            .cloned()
            .collect();
        Some(Self {
            name: name.into(),
            root_id,
            entities,
        })
    }

    /// Instantiates this prefab into `scene` under `parent_id`, remapping all IDs cleanly.
    /// Returns the newly assigned root entity ID.
    pub fn instantiate(
        &self,
        scene: &mut Scene,
        parent_id: Option<u64>,
        offset: Vec3,
    ) -> Option<u64> {
        let source_ids: BTreeSet<_> = self.entities.iter().map(|e| e.id).collect();
        if source_ids.len() != self.entities.len() || !source_ids.contains(&self.root_id) {
            return None;
        }
        let fresh = scene.reserve_entity_ids(self.entities.len())?;
        let mut id_map = BTreeMap::new();
        let mut new_root = None;
        for (nid, src) in fresh.zip(&self.entities) {
            id_map.insert(src.id, nid);
            if src.id == self.root_id {
                new_root = Some(nid);
            }
        }

        for src in &self.entities {
            let mut cloned = src.clone();
            cloned.id = id_map[&src.id];
            if src.id == self.root_id {
                cloned.parent_id = parent_id;
                cloned.position += offset;
            } else {
                cloned.parent_id = src.parent_id.and_then(|pid| id_map.get(&pid).copied());
            }
            scene.entities.push(cloned);
        }
        new_root
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let json = serde_json::to_string_pretty(self)?;
        cairn_base::atomic_write(path, json.as_bytes())
            .with_context(|| format!("Failed to save prefab: {}", path.display()))
    }

    pub fn load(path: &Path) -> Result<Self> {
        let raw = fs::read_to_string(path)
            .with_context(|| format!("Failed to read prefab: {}", path.display()))?;
        serde_json::from_str(&raw)
            .with_context(|| format!("Failed to parse prefab: {}", path.display()))
    }
}

/// Serializable incremental mutation for collab sync, undo deltas, and override layers.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ScenePatchOp {
    SetPosition { id: u64, position: Vec3 },
    SetRotation { id: u64, rotation_deg: Vec3 },
    SetScale { id: u64, scale: Vec3 },
    SetColor { id: u64, color: [f32; 3] },
    SetVisible { id: u64, visible: bool },
    Rename { id: u64, name: String },
    SetParent { id: u64, parent_id: Option<u64> },
    DeleteEntity { id: u64 },
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ScenePatch {
    pub ops: Vec<ScenePatchOp>,
}

impl ScenePatch {
    pub fn apply(&self, scene: &mut Scene) -> usize {
        let mut applied = 0usize;
        for op in &self.ops {
            match op {
                ScenePatchOp::SetPosition { id, position } => {
                    if let Some(e) = scene.entities.iter_mut().find(|e| e.id == *id) {
                        e.position = *position;
                        applied += 1;
                    }
                }
                ScenePatchOp::SetRotation { id, rotation_deg } => {
                    if let Some(e) = scene.entities.iter_mut().find(|e| e.id == *id) {
                        e.rotation_deg = *rotation_deg;
                        applied += 1;
                    }
                }
                ScenePatchOp::SetScale { id, scale } => {
                    if let Some(e) = scene.entities.iter_mut().find(|e| e.id == *id) {
                        e.scale = *scale;
                        applied += 1;
                    }
                }
                ScenePatchOp::SetColor { id, color } => {
                    if let Some(e) = scene.entities.iter_mut().find(|e| e.id == *id) {
                        e.color = *color;
                        applied += 1;
                    }
                }
                ScenePatchOp::SetVisible { id, visible } => {
                    if let Some(e) = scene.entities.iter_mut().find(|e| e.id == *id) {
                        e.visible = *visible;
                        applied += 1;
                    }
                }
                ScenePatchOp::Rename { id, name } => {
                    if let Some(e) = scene.entities.iter_mut().find(|e| e.id == *id) {
                        e.name = name.clone();
                        applied += 1;
                    }
                }
                ScenePatchOp::SetParent { id, parent_id } => {
                    if scene.set_parent(*id, *parent_id) {
                        applied += 1;
                    }
                }
                ScenePatchOp::DeleteEntity { id } => {
                    if scene.delete_entity_recursive(*id) > 0 {
                        applied += 1;
                    }
                }
            }
        }
        applied
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::MeshKind;

    #[test]
    fn prefab_captures_and_instantiates_subtree_with_remapped_ids() {
        let mut scene = Scene::default_demo();
        let parent = scene.add_empty("Tower", None);
        let child = scene.add_entity_with_mesh("Top", Vec3::Y * 2.0, MeshKind::Cube, Some(parent));

        let prefab = Prefab::from_scene(&scene, parent, "TowerPrefab").unwrap();
        assert_eq!(prefab.entities.len(), 2);

        let new_root = prefab
            .instantiate(&mut scene, None, Vec3::new(5.0, 0.0, 0.0))
            .unwrap();
        assert_ne!(new_root, parent);
        let new_child = scene.children_of(Some(new_root));
        assert_eq!(new_child.len(), 1);
        assert_ne!(new_child[0], child);
        assert!((scene.world_position(new_child[0]) - Vec3::new(5.0, 2.0, 0.0)).length() < 1e-4);
    }

    #[test]
    fn respawned_prefabs_and_normal_entities_never_reuse_ids() {
        let mut scene = Scene::default_demo();
        let src = scene.add_empty("source", None);
        scene.add_empty("nested", Some(src));
        let prefab = Prefab::from_scene(&scene, src, "POI").unwrap();
        let first = prefab.instantiate(&mut scene, None, Vec3::ZERO).unwrap();
        let child = scene.children_of(Some(first))[0];
        assert_eq!(scene.delete_entity_recursive(first), 2);
        let second = prefab.instantiate(&mut scene, None, Vec3::ZERO).unwrap();
        let next_child = scene.children_of(Some(second))[0];
        let plain = scene.add_cube("normal", Vec3::ZERO);
        assert!(child < second && second < next_child && next_child < plain);
        let ids: BTreeSet<_> = scene.entities.iter().map(|e| e.id).collect();
        assert_eq!(ids.len(), scene.entities.len());
        let json = serde_json::to_string(&scene).unwrap();
        let mut loaded: Scene = serde_json::from_str(&json).unwrap();
        assert!(loaded.add_empty("after load", None) > plain);
    }

    #[test]
    fn scene_patch_applies_mutations_and_deletions() {
        let mut scene = Scene::default_demo();
        let id = scene.entities[1].id;
        let patch = ScenePatch {
            ops: vec![
                ScenePatchOp::Rename {
                    id,
                    name: "RenamedBase".to_string(),
                },
                ScenePatchOp::SetPosition {
                    id,
                    position: Vec3::new(3.0, 1.0, -2.0),
                },
                ScenePatchOp::SetVisible { id, visible: false },
            ],
        };
        assert_eq!(patch.apply(&mut scene), 3);
        let ent = scene.entities.iter().find(|e| e.id == id).unwrap();
        assert_eq!(ent.name, "RenamedBase");
        assert!(!ent.visible);
        assert_eq!(ent.position, Vec3::new(3.0, 1.0, -2.0));
    }
}
