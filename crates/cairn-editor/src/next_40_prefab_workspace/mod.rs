//! A prefab document bound to one edit-mode scene, and an embeddable RimGui panel.
//! See INTEGRATION.md for the editor's prepare / commit boundary.

mod panel;
mod scene;
#[cfg(test)]
mod tests;

use anyhow::{Result, bail, ensure};
use cairn_scene::Scene;
use cairn_scene::prefab_instance::{
    self as prefab, PrefabAsset, PrefabInstance, PropertyField, SpawnedNode,
};
use glam::Vec3;
use std::collections::{BTreeMap, BTreeSet};

pub use panel::PrefabPanel;

/// A local ID is stable across all instances, unlike a scene entity ID.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scope {
    Field(u64, PropertyField),
    Node(u64),
    All,
}

impl Scope {
    fn matches(&self, change: &prefab::PropertyOverride) -> bool {
        match self {
            Self::Field(id, field) => *id == change.target_local_id && *field == change.field,
            Self::Node(id) => *id == change.target_local_id,
            Self::All => true,
        }
    }
}

/// Consume panel requests in the same frame, before replacing the active document.
#[derive(Debug)]
pub enum Action {
    Spawn {
        parent: Option<u64>,
        offset: Vec3,
    },
    Edit {
        instance: u64,
        before: Box<SpawnedNode>,
        after: Box<SpawnedNode>,
    },
    Apply {
        instance: u64,
        scope: Scope,
    },
    Revert {
        instance: u64,
        scope: Scope,
    },
}

/// One asset and all of its linked instances in the current scene.
#[derive(Clone, Debug, PartialEq)]
pub struct PrefabWorkspace {
    asset: PrefabAsset,
    instances: Vec<PrefabInstance>,
}

/// Complete next state. Keep the previous scene and workspace together for undo.
#[derive(Debug)]
pub struct Commit {
    pub workspace: PrefabWorkspace,
    pub scene: Scene,
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "Prefab dirty tracking API is staged for host integration"
        )
    )]
    pub asset_changed: bool,
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "Prefab dirty tracking API is staged for host integration"
        )
    )]
    pub scene_changed: bool,
    pub focus_entity: u64,
}

impl PrefabWorkspace {
    /// Rebuild override caches from live nodes, even after JSON deserialization.
    pub fn open(asset: PrefabAsset, mut instances: Vec<PrefabInstance>) -> Result<Self> {
        asset.validate()?;
        for node in &asset.nodes {
            ensure!(
                node.parent_local_id.is_none() == (node.local_id == asset.root_local_id),
                "Expected one root at node {}",
                asset.root_local_id
            );
            validate_transform(node.transform)?;
        }

        let mut instance_ids = BTreeSet::new();
        let mut entity_ids = BTreeSet::new();
        for instance in &mut instances {
            ensure!(
                instance_ids.insert(instance.instance_id),
                "Duplicate instance ID"
            );
            ensure!(
                instance.base_version == asset.version,
                "Instance {} needs asset revision {} (loaded {})",
                instance.instance_id,
                instance.base_version,
                asset.version
            );
            let ids: BTreeMap<_, _> = instance
                .nodes
                .iter()
                .map(|n| (n.prefab_local_id, n.instance_entity_id))
                .collect();
            ensure!(
                ids.len() == instance.nodes.len() && ids.len() == asset.nodes.len(),
                "Incomplete or duplicate node mapping"
            );
            ensure!(
                ids.get(&asset.root_local_id) == Some(&instance.root_entity_id),
                "Invalid root mapping"
            );
            for node in &instance.nodes {
                validate_transform(node.transform)?;
                ensure!(
                    entity_ids.insert(node.instance_entity_id),
                    "Duplicate scene binding"
                );
                let source = asset
                    .node(node.prefab_local_id)
                    .ok_or(prefab::PrefabError::NodeNotFound(node.prefab_local_id))?;
                if let Some(parent) = source.parent_local_id {
                    ensure!(
                        node.parent_entity_id.is_some()
                            && ids.get(&parent).copied() == node.parent_entity_id,
                        "Invalid parent for node {}",
                        node.prefab_local_id
                    );
                } else if let Some(parent) = node.parent_entity_id {
                    ensure!(
                        !ids.values().any(|id| *id == parent),
                        "Root parent belongs to the same instance"
                    );
                }
                ensure!(
                    node.properties.get(scene::COMPONENTS)
                        == source.properties.get(scene::COMPONENTS),
                    "Component templates cannot be overridden"
                );
            }
            prefab::refresh_overrides(&asset, instance)?;
        }
        Ok(Self { asset, instances })
    }

    pub fn asset(&self) -> &PrefabAsset {
        &self.asset
    }

    pub fn instances(&self) -> &[PrefabInstance] {
        &self.instances
    }

    fn instance_mut(&mut self, id: u64) -> Result<&mut PrefabInstance> {
        self.instances
            .iter_mut()
            .find(|i| i.instance_id == id)
            .ok_or_else(|| anyhow::anyhow!("Unknown prefab instance {id}"))
    }

    /// Stage all modifications off to the side. No writes to the scene, asset or disk
    /// take place on error, cancellation, or a no-op.
    pub fn prepare(&self, scene: &Scene, action: Action) -> Result<Option<Commit>> {
        let mut next = self.refreshed(scene)?;
        ensure!(
            &next == self,
            "Scene changed. Refresh the prefab before editing."
        );
        let mut output = scene.clone();
        let mut scene_changed = false;
        let focus_entity = match action {
            Action::Spawn { parent, offset } => {
                scene_changed = true;
                next.spawn(&mut output, parent, offset)?
            }
            Action::Edit {
                instance,
                before,
                after,
            } => {
                let live = next.instance_mut(instance)?;
                let id = before.prefab_local_id;
                let node = live
                    .node_by_local_id_mut(id)
                    .ok_or(prefab::PrefabError::NodeNotFound(id))?;
                ensure!(
                    node == before.as_ref(),
                    "The edited node has changed. Reload the draft."
                );
                ensure!(
                    node.instance_entity_id == after.instance_entity_id
                        && id == after.prefab_local_id
                        && node.parent_entity_id == after.parent_entity_id
                        && node.properties.get(scene::COMPONENTS)
                            == after.properties.get(scene::COMPONENTS),
                    "Cannot change node identity, hierarchy or component template"
                );
                ensure!(!after.name.trim().is_empty(), "Node name cannot be empty");
                validate_transform(after.transform)?;
                let entity = node.instance_entity_id;
                *node = *after;
                prefab::refresh_overrides(&self.asset, live)?;
                entity
            }
            Action::Apply { instance, scope } => next.resolve(instance, scope, true)?,
            Action::Revert { instance, scope } => next.resolve(instance, scope, false)?,
        };
        if next == *self {
            return Ok(None);
        }
        if !scene_changed {
            scene_changed = next.write_changes(self, &mut output)?;
        }
        Ok(Some(Commit {
            asset_changed: next.asset.version != self.asset.version,
            workspace: next,
            scene: output,
            scene_changed,
            focus_entity,
        }))
    }

    fn resolve(&mut self, id: u64, scope: Scope, apply: bool) -> Result<u64> {
        let asset = &mut self.asset;
        let target = self
            .instances
            .iter_mut()
            .find(|i| i.instance_id == id)
            .ok_or_else(|| anyhow::anyhow!("Unknown prefab instance {id}"))?;
        let focus = match &scope {
            Scope::Field(local, _) | Scope::Node(local) => {
                target
                    .node_by_local_id(*local)
                    .ok_or(prefab::PrefabError::NodeNotFound(*local))?
                    .instance_entity_id
            }
            Scope::All => target.root_entity_id,
        };
        let Some(change) = target.overrides.iter().find(|ov| scope.matches(ov)) else {
            return Ok(focus);
        };
        if apply && asset.version == u32::MAX {
            bail!("Prefab revision limit reached");
        }
        match (apply, scope) {
            (true, Scope::Field(..)) => {
                // The scene crate's single-field helper alone does not advance the revision.
                prefab::apply_override_to_prefab(asset, change)?;
                asset.version += 1;
                target.base_version = asset.version;
                prefab::refresh_overrides(asset, target)?;
            }
            (true, Scope::Node(local)) => {
                prefab::apply_node_overrides_to_prefab(asset, target, local)?;
            }
            (true, Scope::All) => {
                prefab::apply_all_overrides_to_prefab(asset, target)?;
            }
            (false, Scope::Field(local, field)) => {
                prefab::revert_override(asset, target, local, &field)?;
            }
            (false, Scope::Node(local)) => {
                prefab::revert_node(asset, target, local)?;
            }
            (false, Scope::All) => {
                prefab::revert_all(asset, target)?;
            }
        }
        if apply {
            for peer in &mut self.instances {
                if peer.instance_id != id {
                    // Preserve the peer's overrides against the OLD revision until propagation.
                    prefab::propagate_prefab_to_instance(asset, peer)?;
                }
            }
        }
        Ok(focus)
    }
}

fn validate_transform(transform: prefab::PrefabTransform) -> Result<()> {
    ensure!(
        transform.position.is_finite()
            && transform.rotation_deg.is_finite()
            && transform.scale.is_finite(),
        "Transform must contain only finite numbers"
    );
    Ok(())
}
