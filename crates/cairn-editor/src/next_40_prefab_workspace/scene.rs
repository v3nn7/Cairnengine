//! Only the shared prefab fields are live-bound. Keep the original entity components
//! as a spawn template, so changing a name never rewrites a live script or collider.

use super::{PrefabWorkspace, validate_transform};
use anyhow::{Context, Result, ensure};
use cairn_scene::prefab_instance::{
    InstanceSpawner, PrefabAsset, PrefabNode, PrefabTransform, SpawnedNode, refresh_overrides,
};
use cairn_scene::{Entity, Prefab, Scene};
use glam::Vec3;
use std::collections::BTreeMap;

pub(super) const COMPONENTS: &str = "cairn.entity";

fn transform(entity: &Entity) -> PrefabTransform {
    PrefabTransform {
        position: entity.position,
        rotation_deg: entity.rotation_deg,
        scale: entity.scale,
    }
}

fn tag(node: &SpawnedNode) -> &str {
    node.tags.first().map(String::as_str).unwrap_or("Untagged")
}

fn project(node: &SpawnedNode, entity: &mut Entity) {
    entity.name.clone_from(&node.name);
    entity.position = node.transform.position;
    entity.rotation_deg = node.transform.rotation_deg;
    entity.scale = node.transform.scale;
    entity.visible = node.visible;
    tag(node).clone_into(&mut entity.tag);
}

impl PrefabWorkspace {
    /// Capture an existing subtree and link the original as its first instance.
    /// Root parenting stays local to the scene and is never baked into the asset.
    pub fn capture(scene: &Scene, root: u64, asset_id: u64) -> Result<Self> {
        let source = Prefab::from_scene(scene, root, "").context("Select a scene object first")?;
        let root_entity = source
            .entities
            .iter()
            .find(|e| e.id == root)
            .context("Missing prefab root")?;
        let mut nodes = Vec::with_capacity(source.entities.len());
        for entity in &source.entities {
            let parent = if entity.id == root {
                None
            } else {
                entity.parent_id
            };
            let mut node = PrefabNode::new(entity.id, &entity.name, parent);
            node.visible = entity.visible;
            node.transform = transform(entity);
            node.tags.push(entity.tag.clone());
            node.properties
                .insert(COMPONENTS.into(), serde_json::to_value(entity)?);
            nodes.push(node);
        }
        let asset = PrefabAsset::new(asset_id, &root_entity.name, root, nodes)?;
        let mut linked = InstanceSpawner::new().spawn(&asset, root_entity.parent_id, Vec3::ZERO)?;
        linked.root_entity_id = root;
        for (node, entity) in linked.nodes.iter_mut().zip(&source.entities) {
            node.instance_entity_id = entity.id;
            node.parent_entity_id = entity.parent_id;
        }
        Self::open(asset, vec![linked])?.refreshed(scene)
    }

    /// Pull Inspector/gizmo edits into the existing links after a change event.
    /// A broken link must be explicitly resolved by the host, never guessed by name.
    pub fn refreshed(&self, scene: &Scene) -> Result<Self> {
        let mut next = self.clone();
        let entities: BTreeMap<_, _> = scene.entities.iter().map(|e| (e.id, e)).collect();
        ensure!(
            entities.len() == scene.entities.len(),
            "Duplicate ID in the scene"
        );
        for instance in &mut next.instances {
            for node in &mut instance.nodes {
                let id = node.instance_entity_id;
                let entity = entities
                    .get(&id)
                    .with_context(|| format!("Missing linked entity {id}"))?;
                ensure!(
                    node.parent_entity_id == entity.parent_id,
                    "Entity {id} was reparented"
                );
                if let Some(parent) = entity.parent_id {
                    ensure!(
                        entities.contains_key(&parent),
                        "Missing parent of entity {id}"
                    );
                }
                node.name.clone_from(&entity.name);
                node.visible = entity.visible;
                node.transform = transform(entity);
                validate_transform(node.transform)?;
                if tag(node) != entity.tag {
                    if let Some(first) = node.tags.first_mut() {
                        first.clone_from(&entity.tag);
                    } else {
                        node.tags.push(entity.tag.clone());
                    }
                }
            }
            refresh_overrides(&next.asset, instance)?;
        }
        Ok(next)
    }

    /// Called only on a staged scene. Scene::add_empty advances its private allocator.
    pub(super) fn spawn(
        &mut self,
        scene: &mut Scene,
        parent: Option<u64>,
        offset: Vec3,
    ) -> Result<u64> {
        ensure!(
            offset.is_finite(),
            "Offset must contain only finite numbers"
        );
        if let Some(id) = parent {
            ensure!(
                scene.entities.iter().any(|e| e.id == id),
                "Unknown parent {id}"
            );
        }
        let next_id = self
            .instances
            .iter()
            .map(|i| i.instance_id)
            .max()
            .unwrap_or(0)
            .checked_add(1)
            .context("No remaining instance IDs")?;
        ensure!(next_id < u64::MAX, "No remaining instance IDs");
        // Scene's private allocator increments unchecked. Inspect only the serialized
        // header of the staged copy before asking Scene to reserve the actual IDs.
        let existing = std::mem::take(&mut scene.entities);
        let header = serde_json::to_value(&*scene);
        scene.entities = existing;
        let first = header?["next_id"]
            .as_u64()
            .context("Missing scene allocator")?;
        let end = first
            .checked_add(self.asset.nodes.len() as u64)
            .context("No remaining scene IDs")?;
        ensure!(
            scene.entities.iter().all(|e| !(first..end).contains(&e.id)),
            "Scene allocator overlaps an existing entity"
        );
        let instance =
            InstanceSpawner::with_start_ids(next_id, first).spawn(&self.asset, parent, offset)?;
        for node in &instance.nodes {
            validate_transform(node.transform)?;
            scene.add_empty("", None);
            let entity = scene
                .entities
                .last_mut()
                .context("Scene did not allocate a node")?;
            ensure!(
                entity.id == node.instance_entity_id,
                "Non-contiguous scene IDs"
            );
            if let Some(template) = node.properties.get(COMPONENTS) {
                *entity = serde_json::from_value(template.clone())
                    .context("Invalid component template")?;
            }
            entity.id = node.instance_entity_id;
            entity.parent_id = node.parent_entity_id;
            project(node, entity);
        }
        let root = instance.root_entity_id;
        self.instances.push(instance);
        Ok(root)
    }

    pub(super) fn write_changes(&self, previous: &Self, scene: &mut Scene) -> Result<bool> {
        let mut changed = false;
        let mut entities: BTreeMap<_, _> = scene.entities.iter_mut().map(|e| (e.id, e)).collect();
        // Field edits and propagation leave node order and identity unchanged.
        for (new, old) in self.instances.iter().zip(&previous.instances) {
            for (node, original) in new.nodes.iter().zip(&old.nodes) {
                if node.name != original.name
                    || node.transform != original.transform
                    || node.visible != original.visible
                    || tag(node) != tag(original)
                {
                    let entity = entities
                        .get_mut(&node.instance_entity_id)
                        .context("Missing scene entity during prefab commit")?;
                    project(node, entity);
                    changed = true;
                }
            }
        }
        Ok(changed)
    }
}
