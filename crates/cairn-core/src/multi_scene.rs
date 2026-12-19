//! Additive multi-scene stack with active scene selection and merged entity lookup.

use crate::scene::{Entity, Scene};
use serde::{Deserialize, Serialize};

/// A single scene entry in an additive [`MultiScene`] stack.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoadedScene {
    pub id: String,
    pub scene: Scene,
}

/// Borrowed reference to an entity paired with the ID of the scene that owns it.
#[derive(Debug, Clone, Copy)]
pub struct MergedEntityRef<'a> {
    pub scene_id: &'a str,
    pub entity: &'a Entity,
}

/// Serializable identifier targeting an entity within a specific loaded scene.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct EntityAddress {
    pub scene_id: String,
    pub entity_id: u64,
}

/// Manages an ordered stack of additively loaded [`Scene`] instances.
///
/// The stack is ordered bottom-to-top (index `0` is the base scene; the last element
/// is the most recently loaded additive scene). Merged lookups resolve ID/name
/// collisions in favor of higher (more recently loaded) stack entries.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MultiScene {
    scenes: Vec<LoadedScene>,
    active_scene_id: Option<String>,
}

impl MultiScene {
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a [`MultiScene`] initialized with a single base scene marked active.
    pub fn with_base_scene(id: impl Into<String>, scene: Scene) -> Self {
        let mut stack = Self::new();
        stack.load_additive(id, scene);
        stack
    }

    /// Pushes `scene` onto the top of the additive stack if `id` is not already loaded.
    ///
    /// Returns `true` if the scene was newly loaded, or `false` if a scene with the
    /// same `id` is already present. The first loaded scene automatically becomes active.
    pub fn load_additive(&mut self, id: impl Into<String>, scene: Scene) -> bool {
        let id = id.into();
        if self.is_loaded(&id) {
            return false;
        }
        if self.active_scene_id.is_none() {
            self.active_scene_id = Some(id.clone());
        }
        self.scenes.push(LoadedScene { id, scene });
        true
    }

    /// Removes and returns the scene with `id` from the stack.
    ///
    /// If the unloaded scene was active, active selection falls back to the new top
    /// of the stack, or `None` if no scenes remain.
    pub fn unload(&mut self, id: &str) -> Option<Scene> {
        let idx = self.scenes.iter().position(|s| s.id == id)?;
        let removed = self.scenes.remove(idx);
        if self.active_scene_id.as_deref() == Some(id) {
            self.active_scene_id = self.scenes.last().map(|s| s.id.clone());
        }
        Some(removed.scene)
    }

    pub fn is_loaded(&self, id: &str) -> bool {
        self.scenes.iter().any(|s| s.id == id)
    }

    pub fn len(&self) -> usize {
        self.scenes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.scenes.is_empty()
    }

    pub fn scenes(&self) -> &[LoadedScene] {
        &self.scenes
    }

    pub fn scene_ids(&self) -> Vec<&str> {
        self.scenes.iter().map(|s| s.id.as_str()).collect()
    }

    pub fn active_scene_id(&self) -> Option<&str> {
        self.active_scene_id.as_deref()
    }

    /// Selects an already-loaded scene as the active scene. Returns `false` if not loaded.
    pub fn set_active(&mut self, id: &str) -> bool {
        if self.is_loaded(id) {
            self.active_scene_id = Some(id.to_string());
            true
        } else {
            false
        }
    }

    pub fn active_scene(&self) -> Option<&Scene> {
        let active_id = self.active_scene_id.as_deref()?;
        self.get_scene(active_id)
    }

    pub fn active_scene_mut(&mut self) -> Option<&mut Scene> {
        let active_id = self.active_scene_id.clone()?;
        self.get_scene_mut(&active_id)
    }

    pub fn get_scene(&self, id: &str) -> Option<&Scene> {
        self.scenes.iter().find(|s| s.id == id).map(|s| &s.scene)
    }

    pub fn get_scene_mut(&mut self, id: &str) -> Option<&mut Scene> {
        self.scenes
            .iter_mut()
            .find(|s| s.id == id)
            .map(|s| &mut s.scene)
    }

    /// Looks up an entity by ID across the stack, preferring higher (more recently loaded) scenes.
    pub fn find_entity(&self, entity_id: u64) -> Option<MergedEntityRef<'_>> {
        self.scenes.iter().rev().find_map(|entry| {
            entry
                .scene
                .entities
                .iter()
                .find(|e| e.id == entity_id)
                .map(|entity| MergedEntityRef {
                    scene_id: &entry.id,
                    entity,
                })
        })
    }

    /// Looks up an entity by ID inside a specific loaded scene.
    pub fn find_entity_in(&self, scene_id: &str, entity_id: u64) -> Option<&Entity> {
        self.get_scene(scene_id)?
            .entities
            .iter()
            .find(|e| e.id == entity_id)
    }

    /// Looks up an entity by name across the stack, preferring higher (more recently loaded) scenes.
    pub fn find_entity_by_name(&self, name: &str) -> Option<MergedEntityRef<'_>> {
        self.scenes.iter().rev().find_map(|entry| {
            entry
                .scene
                .entities
                .iter()
                .find(|e| e.name == name)
                .map(|entity| MergedEntityRef {
                    scene_id: &entry.id,
                    entity,
                })
        })
    }

    /// Returns a merged view of all entities across all loaded scenes in stack order (bottom to top).
    pub fn merged_entities(&self) -> Vec<MergedEntityRef<'_>> {
        self.scenes
            .iter()
            .flat_map(|entry| {
                entry
                    .scene
                    .entities
                    .iter()
                    .map(move |entity| MergedEntityRef {
                        scene_id: &entry.id,
                        entity,
                    })
            })
            .collect()
    }

    pub fn total_entity_count(&self) -> usize {
        self.scenes.iter().map(|s| s.scene.entities.len()).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    #[test]
    fn load_unload_and_active_selection_follow_stack_rules() {
        let mut stack = MultiScene::new();
        assert!(stack.is_empty());
        assert_eq!(stack.active_scene_id(), None);
        assert!(stack.active_scene().is_none());

        assert!(stack.load_additive("base", Scene::default_demo()));
        assert!(!stack.load_additive("base", Scene::default_demo()));
        assert_eq!(stack.len(), 1);
        assert_eq!(stack.active_scene_id(), Some("base"));

        let mut overlay = Scene::default_demo();
        overlay.name = "Overlay".to_string();
        assert!(stack.load_additive("overlay", overlay));
        assert_eq!(stack.scene_ids(), vec!["base", "overlay"]);
        // Active scene remains "base" until explicitly switched.
        assert_eq!(stack.active_scene_id(), Some("base"));

        assert!(!stack.set_active("missing"));
        assert!(stack.set_active("overlay"));
        assert_eq!(stack.active_scene_id(), Some("overlay"));
        assert_eq!(stack.active_scene().unwrap().name, "Overlay");

        // Unloading active scene falls back to top of remaining stack.
        let removed = stack.unload("overlay").unwrap();
        assert_eq!(removed.name, "Overlay");
        assert_eq!(stack.active_scene_id(), Some("base"));
        assert!(stack.unload("overlay").is_none());

        stack.unload("base");
        assert!(stack.is_empty());
        assert_eq!(stack.active_scene_id(), None);
    }

    #[test]
    fn merged_entity_lookup_prefers_top_of_stack_and_supports_scoped_lookup() {
        let mut base = Scene::default_demo();
        let _ = base.add_cube("Base Spacer", Vec3::new(0.5, 0.0, 0.0));
        let base_only_id = base.add_cube("Base Only", Vec3::new(1.0, 0.0, 0.0));

        let mut additive = Scene::default_demo();
        let additive_only_id = additive.add_cube("Additive Only", Vec3::new(2.0, 0.0, 0.0));
        // Rename entity 2 in additive scene to test collision precedence.
        if let Some(e) = additive.entities.iter_mut().find(|e| e.id == 2) {
            e.name = "Additive Cairn Base".to_string();
        }

        let base_count = base.entities.len();
        let additive_count = additive.entities.len();

        let mut stack = MultiScene::with_base_scene("base", base);
        stack.load_additive("additive", additive);

        assert_eq!(stack.total_entity_count(), base_count + additive_count);
        assert_eq!(stack.merged_entities().len(), base_count + additive_count);

        // Collision on entity ID 2 resolves to top scene ("additive").
        let top_hit = stack.find_entity(2).unwrap();
        assert_eq!(top_hit.scene_id, "additive");
        assert_eq!(top_hit.entity.name, "Additive Cairn Base");

        // Scoped lookup still reaches the shadowed entity in "base".
        let base_hit = stack.find_entity_in("base", 2).unwrap();
        assert_eq!(base_hit.name, "Cairn Base");

        // Unique entity lookups by ID and name work across scenes.
        assert_eq!(stack.find_entity(base_only_id).unwrap().scene_id, "base");
        assert_eq!(
            stack.find_entity(additive_only_id).unwrap().scene_id,
            "additive"
        );
        assert_eq!(
            stack.find_entity_by_name("Base Only").unwrap().scene_id,
            "base"
        );
        assert_eq!(
            stack.find_entity_by_name("Additive Only").unwrap().scene_id,
            "additive"
        );
        assert!(stack.find_entity(9999).is_none());
        assert!(stack.find_entity_in("unknown", 2).is_none());
    }

    #[test]
    fn mutable_active_scene_and_serialization_round_trip() {
        let mut stack = MultiScene::with_base_scene("main", Scene::default_demo());
        let added = stack
            .active_scene_mut()
            .unwrap()
            .add_cube("Runtime Prop", Vec3::new(0.0, 2.0, 0.0));
        assert!(stack.find_entity(added).is_some());

        let json = serde_json::to_string(&stack).unwrap();
        let restored: MultiScene = serde_json::from_str(&json).unwrap();
        assert_eq!(restored.scene_ids(), vec!["main"]);
        assert_eq!(restored.active_scene_id(), Some("main"));
        assert_eq!(
            restored
                .find_entity_by_name("Runtime Prop")
                .unwrap()
                .entity
                .id,
            added
        );
    }
}
