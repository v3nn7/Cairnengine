use super::*;
use crate::{
    InterpolationMode, MeshKind, RigNode, RotationTrack, SkeletonAsset, SkinJoint, Vec3Track,
    gltf_rig::decode_gltf_skin_for_scene,
};
use cairn_base::{AnimatorStateMachine, TransitionCondition};
use glam::{Mat4, Vec3};

const REST: [(u64, Transform); 1] = [(0, Transform::IDENTITY)];

fn movement(x: f32, end: f32) -> Timeline {
    let mut track = Vec3Track::new(0, InterpolationMode::Linear);
    track.add_keyframe(0., Vec3::X * x);
    track.add_keyframe(2., Vec3::X * end);
    Timeline {
        duration: 2.,
        position_tracks: vec![track],
        ..Timeline::default()
    }
}

fn rotation(q: Quat) -> Timeline {
    let mut track = RotationTrack::new(0, InterpolationMode::Linear);
    assert!(track.add_keyframe(0., q));
    Timeline {
        rotation_tracks: vec![track],
        ..Timeline::default()
    }
}

fn x(pose: &BlendPose) -> f32 {
    pose.timeline().position_tracks[0].sample(0.).unwrap().x
}

fn q(pose: &BlendPose) -> Quat {
    pose.timeline().rotation_tracks[0].sample(0.).unwrap()
}

#[test]
fn gameplay_transition_advances_both_clocks_and_keeps_target_overshoot() {
    let mut sm = AnimatorStateMachine::new("idle");
    sm.add_transition(
        "idle",
        "walk",
        TransitionCondition::FloatGreater {
            param: "speed".into(),
            threshold: 0.5,
        },
    );
    let mut idle = movement(0., 2.);
    idle.current_time = 1.75;
    let mut walk = movement(10., 14.);
    walk.looping = false;
    let mut player =
        BlendPlayer::new("idle", [("idle", idle.clone()), ("walk", walk)], REST).unwrap();
    assert_eq!(x(player.pose()), 1.75);
    sm.set_float("speed", 1.);
    assert!(sm.tick());
    player.crossfade_to(&sm.current_state, 1.).unwrap();
    assert_eq!(player.weight(), 0.);
    player.advance(0.5);
    assert_eq!(player.state_time(), 0.5);
    assert_eq!(player.weight(), 0.5);
    // Idle wrapped to 0.25, walk reached 11.
    assert_eq!(x(player.pose()), 5.625);
    player.crossfade_to(&sm.current_state, 1.).unwrap();
    player.advance(0.75);
    assert_eq!(player.weight(), 1.);
    assert_eq!(player.state_time(), 1.25);
    assert_eq!(x(player.pose()), 12.5);
    player.advance(5.);
    player.advance(5.);
    assert_eq!(player.state_time(), 2.);
    assert_eq!(x(player.pose()), 14.);
    assert_eq!(idle.current_time, 1.75);
    assert!(!idle.playing);
}

#[test]
fn reversal_and_repeated_interrupts_start_at_visible_pose() {
    let a = movement(0., 2.);
    let b = movement(8., 8.);
    let c = movement(20., 20.);
    let mut player = BlendPlayer::new("a", [("a", a), ("b", b), ("c", c)], REST).unwrap();
    player.crossfade_to("b", 1.).unwrap();
    player.advance(0.5);
    assert_eq!(x(player.pose()), 4.25);
    player.crossfade_to("a", 1.).unwrap();
    assert_eq!(x(player.pose()), 4.25);
    player.advance(0.5);
    assert_eq!(x(player.pose()), 2.375);
    player.crossfade_to("c", 1.).unwrap();
    player.advance(0.5);
    assert_eq!(x(player.pose()), 11.1875);
    player.crossfade_to("a", 0.).unwrap();
    assert_eq!(x(player.pose()), 0.);
    assert_eq!(player.weight(), 1.);
    player.advance(0.5);
    assert_eq!(x(player.pose()), 0.5);
}

#[test]
fn absolute_sampling_clamps_and_preserves_step_keys_and_runtime() {
    let mut clip = movement(1., 9.);
    clip.position_tracks[0].interpolation = InterpolationMode::Step;
    clip.position_tracks[0].add_keyframe(1., Vec3::X * 4.);
    let player = BlendPlayer::new("a", [("a", clip), ("b", movement(10., 12.))], REST).unwrap();
    let sample = |time, w| x(&player.sample_pair(("a", time), ("b", 9.), w).unwrap());
    assert_eq!(sample(-3., -1.), 1.);
    assert_eq!(sample(0.99, 0.), 1.);
    assert_eq!(sample(1., 0.25), 6.);
    assert_eq!(sample(1., 2.), 12.);
    assert_eq!(sample(9., 0.), 9.);
    assert_eq!(player.state_time(), 0.);
    assert_eq!(x(player.pose()), 1.);
}

#[test]
fn shortest_arc_is_normalized_even_for_opposite_signs() {
    let a = Quat::from_rotation_y(170_f32.to_radians());
    let b = Quat::from_rotation_y(-170_f32.to_radians());
    let player = BlendPlayer::new(
        "a",
        [
            ("a", rotation(a)),
            ("b", rotation(b)),
            ("neg", rotation(-a)),
        ],
        REST,
    )
    .unwrap();
    let mid = q(&player.sample_pair(("a", 0.), ("b", 0.), 0.5).unwrap());
    assert!((mid * Vec3::Z).abs_diff_eq(Vec3::NEG_Z, 1e-5));
    for i in 0..=64 {
        let pose = player
            .sample_pair(("a", 0.), ("neg", 0.), i as f32 / 64.)
            .unwrap();
        assert!(q(&pose).is_normalized());
        assert!((q(&pose).dot(a).abs() - 1.).abs() < 1e-5);
    }
}

#[test]
fn sparse_states_restore_rest_without_overwriting_uncontrolled_channels() {
    let mut entity = Entity::new(0, "hand", Vec3::X * 2., MeshKind::Cube);
    entity.rotation_deg = Vec3::new(18., 35., -25.);
    entity.scale = Vec3::splat(2.);
    let rest_matrix = entity.model_matrix();
    let mut scene = [entity];
    let mut a = movement(6., 6.);
    a.position_tracks
        .push(Vec3Track::new(77, InterpolationMode::Linear));
    a.rotation_tracks
        .push(RotationTrack::new(0, InterpolationMode::Step));
    let mut b = rotation(Quat::IDENTITY);
    let mut unrelated = Vec3Track::new(99, InterpolationMode::Linear);
    unrelated.add_keyframe(0., Vec3::splat(500.));
    b.position_tracks.push(unrelated);
    let mut player = BlendPlayer::new(
        "a",
        [("a", a), ("b", b), ("rest", Timeline::default())],
        entity_rest(&scene),
    )
    .unwrap();
    assert_eq!(player.pose().timeline().position_tracks.len(), 1);
    scene[0].scale = Vec3::splat(3.);
    player.crossfade_to("b", 1.).unwrap();
    player.advance(0.5);
    player.pose().timeline().apply_to_entities(&mut scene);
    assert_eq!(scene[0].position, Vec3::X * 4.);
    assert_eq!(scene[0].scale, Vec3::splat(3.));
    player.advance(0.5);
    player.pose().timeline().apply_to_entities(&mut scene);
    assert_eq!(scene[0].position, Vec3::X * 2.);
    assert!(scene[0].rotation_deg.abs_diff_eq(Vec3::ZERO, 1e-5));
    player.crossfade_to("rest", 0.).unwrap();
    scene[0].scale = Vec3::splat(2.);
    player.pose().timeline().apply_to_entities(&mut scene);
    assert!(scene[0].model_matrix().abs_diff_eq(rest_matrix, 1e-5));
}

#[test]
fn gltf_blends_before_hierarchy_in_mesh_space_and_joint_order() {
    let ids = [90, 1, 333, 503, 7];
    let (rig, clip) = decode_gltf_skin_for_scene(
        include_bytes!("../../examples/joint_palette.gltf"),
        &[include_bytes!("../../examples/joint_palette.bin")],
        0,
        0,
        Some(0),
        &ids,
    )
    .unwrap();
    // The animated helper is deliberately not a joint. The remaining rest
    // transforms and inverse binds are supplied by the imported Skeleton.
    let rest = [
        (503, Transform::from_translation(Vec3::X * 2.)),
        (333, Transform::from_translation(Vec3::Y)),
    ];
    let mut reference = rig.bind_clip(&clip).unwrap();
    let player = BlendPlayer::new(
        "bind",
        [("bind", Timeline::default()), ("hinge", clip.clone())],
        rest,
    )
    .unwrap();
    let mut out = [Mat4::ZERO; 2];
    for w in [0., 0.5, 1., 0.25, 0.5, 0.] {
        let pose = player.sample_pair(("bind", 0.), ("hinge", 2.), w).unwrap();
        pose.write_palette(&rig, &mut out).unwrap();
        let expected = reference.sample_at(2. * w).unwrap();
        for (got, want) in out.iter().zip(expected) {
            assert!(got.abs_diff_eq(*want, 2e-5), "{got:?} != {want:?}");
        }
        // Interpolating final matrices would shrink this vector mid-fade.
        assert!((out[1].transform_vector3(Vec3::X).length() - 1.).abs() < 1e-5);
    }
}

#[test]
fn singular_mesh_does_not_publish_a_partial_palette_or_poison_next_frame() {
    let rig = SkeletonAsset {
        mesh_node: 0,
        nodes: vec![RigNode {
            id: 0,
            parent: None,
            rest: Transform::IDENTITY,
        }],
        joints: vec![SkinJoint {
            node: 0,
            inverse_bind: Mat4::IDENTITY,
        }],
    }
    .compile()
    .unwrap();
    let mut scale = Vec3Track::new(0, InterpolationMode::Linear);
    scale.add_keyframe(0., Vec3::new(-1., 1., 1.));
    let flip = Timeline {
        scale_tracks: vec![scale],
        ..Timeline::default()
    };
    let mut player = BlendPlayer::new(
        "rest",
        [("rest", Timeline::default()), ("flip", flip)],
        REST,
    )
    .unwrap();
    player.crossfade_to("flip", 1.).unwrap();
    player.advance(0.5);
    let previous = Mat4::from_translation(Vec3::Y);
    let mut output = [previous];
    assert!(player.pose().write_palette(&rig, &mut output).is_err());
    assert_eq!(output[0], previous);
    player.advance(0.5);
    player.pose().write_palette(&rig, &mut output).unwrap();
    assert_eq!(output[0], Mat4::IDENTITY);
    assert!(player.pose().write_palette(&rig, &mut []).is_err());
}

#[test]
fn shuffled_channels_and_substeps_match_one_absolute_evaluation() {
    let mut a = movement(2., 6.);
    a.position_tracks[0].interpolation = InterpolationMode::SmoothStep;
    let mut extra = Vec3Track::new(42, InterpolationMode::Step);
    extra.add_keyframe(0., Vec3::Y * 3.);
    a.position_tracks.insert(0, extra.clone());
    let mut b = movement(10., 10.);
    extra.add_keyframe(0., Vec3::Y * 7.);
    b.position_tracks.push(extra);
    b.rotation_tracks = rotation(Quat::from_rotation_z(1.5)).rotation_tracks;
    let rest = [(42, Transform::IDENTITY), REST[0]];
    let mut player = BlendPlayer::new("a", [("a", a), ("b", b)], rest).unwrap();
    player.crossfade_to("b", 1.).unwrap();
    let mut substeps = player.clone();
    player.advance(0.5);
    for _ in 0..32 {
        substeps.advance(1. / 64.);
    }
    let direct = player.sample_pair(("a", 0.5), ("b", 0.5), 0.5).unwrap();
    for pose in [player.pose(), substeps.pose(), &direct] {
        let tracks = &pose.timeline().position_tracks;
        assert_eq!((tracks[0].entity_id, tracks[1].entity_id), (0, 42));
        assert_eq!(x(pose), 6.3125);
        assert_eq!(tracks[1].sample(0.), Some(Vec3::Y * 5.));
        assert!((q(pose).dot(Quat::from_rotation_z(0.75)).abs() - 1.).abs() < 1e-5);
    }
}

#[test]
fn invalid_commands_are_atomic_and_malformed_data_is_rejected() {
    let a = movement(1., 2.);
    let b = movement(4., 8.);
    let mut p = BlendPlayer::new("a", [("a", a.clone()), ("b", b.clone())], REST).unwrap();
    p.crossfade_to("b", 1.).unwrap();
    p.advance(0.25);
    let old = x(p.pose());
    for dt in [f32::NAN, f32::INFINITY, -1.] {
        p.advance(dt);
        assert!(p.crossfade_to("a", dt).is_err());
    }
    assert!(p.crossfade_to("absent", 0.).is_err());
    assert!(p.sample_pair(("a", f32::NAN), ("b", 0.), 1.).is_err());
    assert!(p.sample_pair(("a", 0.), ("b", 0.), f32::INFINITY).is_err());
    assert_eq!(
        (p.state(), p.state_time(), p.weight(), x(p.pose())),
        ("b", 0.25, 0.25, old)
    );
    assert!(BlendPlayer::new("a", [("a", a.clone()), ("a", b.clone())], REST).is_err());
    assert!(BlendPlayer::new("a", [("a", a.clone())], [REST[0], REST[0]]).is_err());
    let mut malformed = a;
    malformed.position_tracks.push(b.position_tracks[0].clone());
    assert!(BlendPlayer::new("a", [("a", malformed)], REST).is_err());
    let invalid = [(0, Transform::from_rotation(Quat::from_array([0.; 4])))];
    assert!(BlendPlayer::new("b", [("b", b)], invalid).is_err());
}
