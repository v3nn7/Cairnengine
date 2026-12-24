//! Coalesced scene history for property edits. The serialized entity is the
//! authoritative dirty boundary; widgets need not remember to flag every field.
use cairn_scene::{Entity, Scene};
/// Keep the authoring workspace history aligned with scene history on every action.
pub(super) fn record(
    authoring: &mut crate::authoring::Authoring,
    undo: &mut Vec<Scene>,
    redo: &mut Vec<Scene>,
    before: Scene,
    limit: usize,
) {
    authoring.push_undo_with_limit(limit);
    undo.push(before);
    let remove = undo.len().saturating_sub(limit);
    undo.drain(..remove);
    redo.clear();
}

#[derive(Default)]
pub(super) struct Group {
    active: Option<(u64, u32)>,
}
impl Group {
    pub fn clear(&mut self) {
        self.active = None;
    }
    /// True means this genuine change starts a new undoable operation.
    fn event(&mut self, changed: bool, key: Option<(u64, u32)>) -> bool {
        if !changed {
            if self.active != key {
                self.clear();
            }
            return false;
        }
        let start = key.is_none() || self.active != key;
        self.active = key;
        start
    }
    /// Inspect the authoritative wire state, then reconstruct a true previous
    /// scene only when needed. Continuous drags/text edits share one snapshot.
    pub fn capture(&mut self, scene: &Scene, before: &Entity, widget: Option<u32>) -> Capture {
        let Some(after) = scene.entities.iter().find(|e| e.id == before.id) else {
            self.clear();
            return Capture::default();
        };
        // Most components derive Serialize but not PartialEq; equality here is
        // exactly what the document writer sees, including future components.
        let changed = match (serde_json::to_value(before), serde_json::to_value(after)) {
            (Ok(a), Ok(b)) => a != b,
            _ => true, // A serialization issue may never hide a changed document.
        };
        let key = widget.map(|id| (before.id, id));
        let prior = if self.event(changed, key) {
            let mut snapshot = scene.clone();
            *snapshot
                .entities
                .iter_mut()
                .find(|e| e.id == before.id)
                .unwrap() = before.clone();
            Some(snapshot)
        } else {
            None
        };
        Capture { changed, prior }
    }
}
#[derive(Default)]
pub(super) struct Capture {
    pub changed: bool,
    pub prior: Option<Scene>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use cairn_components::comp_post_process::PostProcessVolumeComponent;
    use cairn_scene::{
        AudioSourceComponent, CameraComponent, RigidbodyComponent,
        ScriptComponent,
    };
    fn undo_redo_roundtrip(mutate: impl FnOnce(&mut Entity)) {
        let mut scene = Scene::default_demo();
        let before = scene.entities[0].clone();
        let old_json = serde_json::to_value(&scene).unwrap();
        mutate(&mut scene.entities[0]);
        let new_json = serde_json::to_value(&scene).unwrap();
        let mut group = Group::default();
        let capture = group.capture(&scene, &before, None);
        assert!(capture.changed);
        let mut undo = vec![capture.prior.unwrap()];
        let redo = scene.clone();
        let restored = undo.pop().unwrap();
        use cairn_scene::next_38_save_migrations::{ReadPolicy, decode, encode};
        let restored = decode(&encode(&restored).unwrap(), ReadPolicy::RequireChecksum)
            .unwrap()
            .scene;
        let redo = decode(&encode(&redo).unwrap(), ReadPolicy::RequireChecksum)
            .unwrap()
            .scene;
        assert_eq!(serde_json::to_value(restored).unwrap(), old_json);
        assert_eq!(serde_json::to_value(redo).unwrap(), new_json);
    }
    #[test]
    fn component_only_edits_and_material_and_transform_have_real_before_snapshots() {
        undo_redo_roundtrip(|e| {
            e.rigidbody = Some(RigidbodyComponent {
                mass: 3.,
                ..Default::default()
            });
        });
        undo_redo_roundtrip(|e| {
            e.box_collider = None;
        });
        undo_redo_roundtrip(|e| {
            e.camera_component = Some(CameraComponent::default());
        });
        undo_redo_roundtrip(|e| {
            e.audio_source = Some(AudioSourceComponent::default());
        });
        undo_redo_roundtrip(|e| {
            e.script = Some(ScriptComponent::default());
        });
        undo_redo_roundtrip(|e| {
            e.position = glam::Vec3::Y;
            e.color = [0.1, 0.2, 0.3];
        });
        undo_redo_roundtrip(|e| {
            e.post_process_volume = Some(PostProcessVolumeComponent::default());
        });
    }
    #[test]
    fn active_widget_drag_and_text_frames_have_one_snapshot() {
        let mut group = Group::default();
        let mut scene = Scene::default_demo();
        let start = scene.entities[0].clone();
        scene.entities[0].roughness = 0.1;
        let first = group.capture(&scene, &start, Some(12));
        assert!(first.changed && first.prior.is_some());
        for v in [0.2, 0.3, 0.4] {
            let before = scene.entities[0].clone();
            scene.entities[0].roughness = v;
            let edit = group.capture(&scene, &before, Some(12));
            assert!(edit.changed && edit.prior.is_none());
        }
        let before = scene.entities[0].clone();
        let still = group.capture(&scene, &before, Some(12));
        assert!(!still.changed && still.prior.is_none());
        group.clear();
        scene.entities[0].roughness = 0.6;
        assert!(group.capture(&scene, &before, Some(12)).prior.is_some());
        let before = scene.entities[0].clone();
        scene.entities[0].name.push('x');
        assert!(group.capture(&scene, &before, Some(99)).prior.is_some());
        let restored = first.prior.unwrap();
        assert_eq!(restored.entities[0].roughness, start.roughness);
    }
    #[test]
    fn record_scene_history_caps_and_invalidates_redo() {
        let mut authoring = crate::authoring::Authoring::default();
        let mut undo = Vec::new();
        let mut redo = vec![Scene::default_demo()];
        for i in 0..5 {
            let mut s = Scene::default_demo();
            s.name = format!("frame-{i}");
            record(&mut authoring, &mut undo, &mut redo, s, 3);
        }
        assert!(redo.is_empty());
        assert_eq!(undo.len(), 3);
        assert_eq!(undo[0].name, "frame-2");
    }
    #[test]
    fn no_op_and_new_entity_widget() {
        let mut group = Group::default();
        let mut scene = Scene::default_demo();
        let e = scene.entities[0].clone();
        assert!(!group.capture(&scene, &e, None).changed);
        scene.entities[0].name.push('x');
        assert!(group.capture(&scene, &e, Some(1)).prior.is_some());
        let e2 = scene.entities[1].clone();
        scene.entities[1].name.push('y');
        assert!(group.capture(&scene, &e2, Some(1)).prior.is_some());
    }
}
