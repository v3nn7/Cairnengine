use cairn_base::{AnimatorStateMachine, TransitionCondition};
use cairn_scene::{
    Entity, InterpolationMode, MeshKind, PlayInput, PlaySession, Scene, Timeline, Vec3Track,
    actor_animation::ActorAnimation,
};
use cairn_scene::{
    gltf_rig::decode_gltf_skin, next_24_animation_blend::BlendPlayer, next_25_limb_ik::*,
    next_26_animation_layers::*, scene_graph_eval::Transform,
};
use glam::{Mat4, Vec3};
const GLTF: &[u8] = include_bytes!("../examples/joint_palette.gltf");
const BIN: &[u8] = include_bytes!("../examples/joint_palette.bin");
fn k(id: u64, from: Vec3, to: Vec3) -> Vec3Track {
    let mut t = Vec3Track::new(id, InterpolationMode::Linear);
    t.add_keyframe(0., from);
    t.add_keyframe(1., to);
    t
}
fn clip(t: Vec3Track) -> Timeline {
    Timeline {
        duration: 1.,
        position_tracks: vec![t],
        ..Default::default()
    }
}
#[test]
fn authored_clip_state_changes_actual_scene_before_physics_without_touching_source() {
    let mut s = Scene::default_demo();
    s.entities.clear();
    s.entities
        .push(Entity::new(2, "actor", Vec3::ZERO, MeshKind::Cube));
    let mut child = Entity::new(3, "animated child", Vec3::ZERO, MeshKind::Cube);
    child.parent_id = Some(2);
    s.entities.push(child);
    let mut machine = AnimatorStateMachine::new("idle");
    machine.add_transition(
        "idle",
        "moving",
        TransitionCondition::BoolEquals {
            param: "move".into(),
            expected: true,
        },
    );
    s.play_animators.push(ActorAnimation {
        actor: 2,
        machine,
        clips: [
            ("idle".into(), clip(k(3, Vec3::ZERO, Vec3::ZERO))),
            ("moving".into(), clip(k(3, Vec3::X * 2., Vec3::X * 4.))),
        ]
        .into_iter()
        .collect(),
        fade_seconds: 1.,
    });
    s.validate_animators().unwrap();
    let wire = serde_json::to_string(&s).unwrap();
    let mut scene: Scene = serde_json::from_str(&wire).unwrap();
    let mut p = PlaySession::begin(&scene);
    p.set_animation_bool(2, "move", true).unwrap();
    p.step(
        &mut scene,
        PlayInput {
            dt: 0.5,
            ..Default::default()
        },
    );
    assert_eq!(p.actor_animation_state(2), Some("moving"));
    assert!((scene.world_position(3).x - 1.5).abs() < 1e-5);
    assert!(p.actor_animation_pose(2).is_some());
    assert_eq!(scene.play_animators[0].machine.current_state, "idle");
}
#[test]
fn same_imported_rig_receives_base_overlay_then_limb_goal_and_publishes_mesh_matrix_on_success_only()
 {
    let (rig, base) = decode_gltf_skin(GLTF, &[BIN], 0, 0, Some(0)).unwrap();
    // Ancestor 4 moves the entire mesh as well as the joints; local palettes alone cannot recover this.
    let base_rest = [
        (0, Transform::IDENTITY),
        (1, Transform::IDENTITY),
        (2, Transform::IDENTITY),
        (3, Transform::IDENTITY),
        (4, Transform::IDENTITY),
    ];
    let mix = BlendPlayer::new("base", [("base", base.clone())], base_rest).unwrap();
    let overlay = clip(k(4, Vec3::new(14., 0., 3.), Vec3::new(14., 0., 3.)));
    let overlay_sampler = rig.bind_clip(&overlay).unwrap();
    let layer = Layer {
        sample: Sample::at(&overlay_sampler, 0.).unwrap(),
        blend: Blend::Override,
        weight: 1.,
        mask: None,
    };
    let chain = rig.bind_limb([3, 2, 1]).unwrap();
    let mut sample = rig.bind_clip(&base).unwrap();
    assert_eq!(sample.sampled_mesh_world(), Mat4::IDENTITY);
    let plain = sample.sample_layered_at(0., &[layer]).unwrap().to_vec();
    let mesh = sample.sampled_mesh_world();
    assert!((mesh.w_axis.x - 16.).abs() < 1e-5);
    assert!(sample.sample_at(f32::NAN).is_err());
    assert_eq!(sample.sampled_mesh_world(), mesh);
    let goal = LimbGoal {
        limb: &chain,
        target: LimbTarget::new(Vec3::new(16.8, 1.3, 3.)),
        limits: Default::default(),
    };
    let mut out = vec![Mat4::IDENTITY; rig.joint_count()];
    let m = mix
        .pose()
        .write_layered_palette(&rig, &[layer], &[goal], &mut out)
        .unwrap();
    assert_eq!(m, mesh);
    assert_ne!(out, plain);
    assert!(out.iter().all(|m| m.is_finite()));
}
