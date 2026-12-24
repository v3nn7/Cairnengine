use cairn_base::AnimatorStateMachine;
use cairn_scene::next_38_save_migrations::{ReadPolicy, decode, encode};
use cairn_scene::{
    Entity, InterpolationMode, MeshKind, RotationTrack, Scene, Timeline, Vec3Track,
    actor_animation::ActorAnimation,
};
use glam::{Quat, Vec3};

fn position(id: u64) -> Vec3Track {
    let mut t = Vec3Track::new(id, InterpolationMode::Linear);
    t.add_keyframe(0., Vec3::ZERO);
    t.add_keyframe(1., Vec3::ONE);
    t
}
fn rotation(id: u64) -> RotationTrack {
    let mut t = RotationTrack::new(id, InterpolationMode::Linear);
    t.add_keyframe(0., Quat::IDENTITY);
    t.add_keyframe(1., Quat::from_rotation_y(0.5));
    t
}
fn actor(id: u64, clip: Timeline) -> ActorAnimation {
    ActorAnimation {
        actor: id,
        machine: AnimatorStateMachine::new("idle"),
        clips: [("idle".into(), clip)].into_iter().collect(),
        fade_seconds: 0.18,
    }
}
fn example() -> Scene {
    let mut scene = Scene::default_demo();
    scene.entities.clear();
    for (id, parent) in [(2, None), (3, Some(2)), (4, Some(3)), (5, None)] {
        let mut e = Entity::new(id, "fixture", Vec3::ZERO, MeshKind::Cube);
        e.parent_id = parent;
        scene.entities.push(e);
    }
    scene.play_animators.push(actor(
        2,
        Timeline {
            duration: 1.,
            position_tracks: vec![position(3)],
            rotation_tracks: vec![rotation(4)],
            scale_tracks: vec![position(2)],
            ..Default::default()
        },
    ));
    scene.play_animators.push(actor(
        3,
        Timeline {
            duration: 1.,
            position_tracks: vec![position(4)],
            ..Default::default()
        },
    ));
    scene.play_animators.push(actor(
        5,
        Timeline {
            duration: 1.,
            position_tracks: vec![position(5)],
            ..Default::default()
        },
    ));
    scene.play_timeline = Some(Timeline {
        duration: 1.,
        position_tracks: vec![position(4), position(5)],
        rotation_tracks: vec![rotation(3)],
        scale_tracks: vec![position(4)],
        ..Default::default()
    });
    scene
}

#[test]
fn recursive_deletion_prunes_actor_roots_and_all_three_channels_and_saves() {
    let mut scene = example();
    scene.validate_animators().unwrap();
    // Editor push_undo/undo/redo stores and restores full Scene clones.
    let before = scene.clone();
    let before_wire = encode(&before).unwrap();
    assert_eq!(scene.delete_entity_recursive(3), 2);
    assert_eq!(
        scene
            .play_animators
            .iter()
            .map(|a| a.actor)
            .collect::<Vec<_>>(),
        vec![2, 5]
    );
    let retained = &scene.play_animators[0].clips["idle"];
    assert!(retained.position_tracks.is_empty() && retained.rotation_tracks.is_empty());
    assert_eq!(retained.scale_tracks[0].entity_id, 2);
    assert_eq!(
        scene.play_animators[1].clips["idle"].position_tracks[0].entity_id,
        5
    );
    let global = scene.play_timeline.as_ref().unwrap();
    assert_eq!(
        global
            .position_tracks
            .iter()
            .map(|t| t.entity_id)
            .collect::<Vec<_>>(),
        vec![5]
    );
    assert!(global.rotation_tracks.is_empty() && global.scale_tracks.is_empty());
    scene.validate_animators().unwrap();
    let after = scene.clone();
    let after_wire = encode(&after).unwrap();
    let loaded = decode(&after_wire, ReadPolicy::RequireChecksum)
        .unwrap()
        .scene;
    assert_eq!(encode(&loaded).unwrap(), after_wire);
    // Exact state restoration including actor/descendant tracks by the actual
    // Scene clone representation used in Editor's undo stack.
    scene = before;
    scene.validate_animators().unwrap();
    assert_eq!(encode(&scene).unwrap(), before_wire);
    scene = after;
    scene.validate_animators().unwrap();
    assert_eq!(encode(&scene).unwrap(), after_wire);
    assert_eq!(scene.delete_entity_recursive(3), 0);
    assert_eq!(encode(&scene).unwrap(), after_wire);
}
