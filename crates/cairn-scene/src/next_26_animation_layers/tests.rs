use super::*;
use crate::{
    InterpolationMode, RigNode, RotationTrack, SkeletonAsset, SkinJoint, Timeline, Vec3Track,
};
use glam::Mat4;
use std::f32::consts::{FRAC_PI_2, FRAC_PI_4};

fn rig_with(parent: Transform, helper: Transform) -> Skeleton {
    // Children first. Node 30 is an unskinned helper and 60 is another root.
    let node = |id, parent, rest| RigNode { id, parent, rest };
    SkeletonAsset {
        mesh_node: 90,
        nodes: vec![
            node(40, Some(30), Transform::from_translation(Vec3::Y)),
            node(90, Some(10), Transform::from_translation(2. * Vec3::X)),
            node(30, Some(20), helper),
            node(50, Some(10), Transform::IDENTITY),
            node(20, Some(10), parent),
            node(60, None, Transform::IDENTITY),
            node(
                10,
                None,
                Transform::from_translation(Vec3::new(11., 0., 3.)),
            ),
        ],
        joints: vec![
            SkinJoint {
                node: 40,
                inverse_bind: Mat4::from_translation(-2. * Vec3::Y),
            },
            SkinJoint {
                node: 20,
                inverse_bind: Mat4::IDENTITY,
            },
        ],
    }
    .compile()
    .unwrap()
}

fn rig() -> Skeleton {
    rig_with(
        Transform::from_translation(2. * Vec3::X),
        Transform::from_translation(Vec3::Y),
    )
}

fn vector(node: u64, v: Vec3) -> Vec3Track {
    let mut track = Vec3Track::new(node, InterpolationMode::Linear);
    track.add_keyframe(0., v);
    track
}

fn rotation(node: u64, q: Quat) -> RotationTrack {
    let mut track = RotationTrack::new(node, InterpolationMode::Linear);
    assert!(track.add_keyframe(0., q));
    track
}

fn layer<'a>(sampler: &'a SkinSampler<'a>) -> Layer<'a> {
    Layer {
        sample: Sample::at(sampler, 0.).unwrap(),
        weight: 1.,
        mask: None,
        blend: Blend::Override,
    }
}

fn close(a: Quat, b: Quat) {
    assert!(a.is_normalized());
    assert!((1. - a.dot(b).abs()).abs() < 1e-5, "{a:?} != {b:?}");
}

#[test]
fn branch_passes_through_helpers_without_touching_siblings_or_other_roots() {
    let rig = rig();
    let mut mask = BoneMask::new(&rig, -1.).unwrap();
    mask.set_branch(20, 0.35).unwrap();
    mask.set(30, 0.).unwrap();
    assert_eq!(mask.weight(20).unwrap(), 0.35);
    assert_eq!(mask.weight(30).unwrap(), 0.);
    assert_eq!(mask.weight(40).unwrap(), 0.35);
    mask.set_branch(30, 2.).unwrap();
    assert_eq!(mask.weight(40).unwrap(), 1.);
    for id in [10, 50, 60, 90] {
        assert_eq!(mask.weight(id).unwrap(), 0.);
    }
    assert!(mask.set_branch(99, 0.5).is_err());
    assert!(mask.set_branch(20, f32::NAN).is_err());
    assert_eq!(mask.weight(20).unwrap(), 0.35);
    assert_eq!(mask.weight(40).unwrap(), 1.);
}

#[test]
fn sparse_override_uses_short_arc_and_product_of_weights() {
    let rig = rig();
    let mut mask = BoneMask::new(&rig, 0.).unwrap();
    mask.set(20, 0.5).unwrap();
    let clip = Timeline {
        position_tracks: vec![
            Vec3Track::new(20, InterpolationMode::Linear),
            vector(999, Vec3::Y),
        ],
        rotation_tracks: vec![rotation(20, -Quat::from_rotation_z(FRAC_PI_2))],
        ..Default::default()
    };
    let sampler = rig.bind_clip(&clip).unwrap();
    let layers = [Layer {
        weight: 0.5,
        mask: Some(&mask),
        ..layer(&sampler)
    }];
    let stack = LayerStack::new(&rig, &layers).unwrap();
    let base = Transform::from_trs(Vec3::Z, Quat::IDENTITY, Vec3::new(-2., 3., 4.));
    let mixed = stack.compose_node(20, base).unwrap();
    close(mixed.rotation, Quat::from_rotation_z(FRAC_PI_2 * 0.25));
    assert_eq!(mixed.translation, base.translation);
    assert_eq!(mixed.scale, base.scale);
    assert_eq!(stack.compose_node(40, base).unwrap(), base);
    assert!(stack.compose_node(999, base).is_err());
}

#[test]
fn explicit_reference_uses_local_right_delta_and_scale_ratios() {
    let rig = rig();
    let origin = Quat::from_rotation_y(0.7);
    let reference = Timeline {
        position_tracks: vec![vector(20, Vec3::new(3., 2., 1.))],
        rotation_tracks: vec![rotation(20, origin)],
        scale_tracks: vec![vector(20, Vec3::new(-2., 4., 3.))],
        ..Default::default()
    };
    let clip = Timeline {
        position_tracks: vec![vector(20, Vec3::new(5., 6., 7.))],
        rotation_tracks: vec![rotation(20, -(origin * Quat::from_rotation_x(FRAC_PI_2)))],
        scale_tracks: vec![vector(20, Vec3::new(-4., 8., 3.))],
        ..Default::default()
    };
    let reference = rig.bind_clip(&reference).unwrap();
    let sampler = rig.bind_clip(&clip).unwrap();
    let layers = [Layer {
        weight: 0.5,
        blend: Blend::Additive(Sample::at(&reference, 0.).unwrap()),
        ..layer(&sampler)
    }];
    let base = Transform::from_trs(
        Vec3::splat(10.),
        Quat::from_rotation_z(1.),
        Vec3::new(3., 4., 5.),
    );
    let mixed = LayerStack::new(&rig, &layers)
        .unwrap()
        .compose_node(20, base)
        .unwrap();
    assert_eq!(mixed.translation, Vec3::new(11., 12., 13.));
    close(
        mixed.rotation,
        base.rotation * Quat::from_rotation_x(FRAC_PI_4),
    );
    assert_eq!(mixed.scale, Vec3::new(4.5, 6., 5.));
}

#[test]
fn layers_follow_slice_order_and_reset_each_frame() {
    let rig = rig();
    let (x, z) = (Quat::from_rotation_x(0.8), Quat::from_rotation_z(1.1));
    let turn = Timeline {
        rotation_tracks: vec![rotation(20, z)],
        ..Default::default()
    };
    let tilt = Timeline {
        rotation_tracks: vec![rotation(20, x)],
        ..Default::default()
    };
    let turn = rig.bind_clip(&turn).unwrap();
    let tilt = rig.bind_clip(&tilt).unwrap();
    let a = layer(&turn);
    let b = Layer {
        blend: Blend::AdditiveRest,
        ..layer(&tilt)
    };
    let mut locals = Vec::new();
    for (layers, expected) in [([a, b], z * x), ([a, b], z * x), ([b, a], z)] {
        LayerStack::new(&rig, &layers)
            .unwrap()
            .compose_locals(&mut locals)
            .unwrap();
        close(locals[rig.index[&20]].rotation, expected);
    }
    LayerStack::new(&rig, &[])
        .unwrap()
        .compose_locals(&mut locals)
        .unwrap();
    assert!(locals.iter().zip(&rig.nodes).all(|(tr, n)| *tr == n.rest));
}

#[test]
fn masked_parent_still_moves_unmasked_tip_through_scaled_rotated_helper() {
    let parent = Transform::from_trs(2. * Vec3::X, Quat::IDENTITY, Vec3::new(2., 1., 3.));
    let helper = Transform::from_trs(Vec3::Y, Quat::from_rotation_z(0.6), Vec3::ONE);
    let rig = rig_with(parent, helper);
    let turn = Quat::from_rotation_z(FRAC_PI_2);
    let upper = Timeline {
        rotation_tracks: vec![rotation(20, turn)],
        position_tracks: vec![vector(40, Vec3::splat(50.)), vector(30, Vec3::ZERO)],
        ..Default::default()
    };
    let sampler = rig.bind_clip(&upper).unwrap();
    let mut mask = BoneMask::new(&rig, 0.).unwrap();
    mask.set(20, 1.).unwrap();
    let layers = [Layer {
        mask: Some(&mask),
        ..layer(&sampler)
    }];
    let mut locals = Vec::new();
    LayerStack::new(&rig, &layers)
        .unwrap()
        .compose_locals(&mut locals)
        .unwrap();
    assert_eq!(locals[rig.index[&30]], helper);
    assert_eq!(locals[rig.index[&40]].translation, Vec3::Y);

    // Feed the existing skin sampler a single frame without requiring the runtime hook.
    let mut frame = Timeline::default();
    for (node, tr) in rig.nodes.iter().zip(locals) {
        frame.position_tracks.push(vector(node.id, tr.translation));
        frame.rotation_tracks.push(rotation(node.id, tr.rotation));
        frame.scale_tracks.push(vector(node.id, tr.scale));
    }
    let mut skin = rig.bind_clip(&frame).unwrap();
    let matrices = skin.sample_at(0.).unwrap();
    let expected_parent = Mat4::from_quat(turn) * Mat4::from_scale(parent.scale);
    let expected_tip = expected_parent
        * helper.to_matrix()
        * Mat4::from_translation(Vec3::Y)
        * Mat4::from_translation(-2. * Vec3::Y);
    assert!(matrices[0].abs_diff_eq(expected_tip, 2e-5));
    assert!(matrices[1].abs_diff_eq(expected_parent, 2e-5));
}

#[test]
fn animator_reverse_loop_is_distinct_from_exact_end_scrubbing() {
    let rig = rig();
    let mut pos = vector(20, 2. * Vec3::X);
    pos.add_keyframe(2., 4. * Vec3::X);
    let clip = Timeline {
        duration: 2.,
        position_tracks: vec![pos],
        ..Default::default()
    };
    let sampler = rig.bind_clip(&clip).unwrap();
    let state = AnimatorLayer {
        additive: true,
        state_time: -0.5,
        weight: 0.5,
        ..Default::default()
    };
    let live = Layer::from_animator(&state, &sampler, None).unwrap();
    let end = Layer {
        sample: Sample::at(&sampler, 10.).unwrap(),
        ..live
    };
    let base = Transform::from_translation(10. * Vec3::X);
    for (item, expected) in [(live, 10.75), (end, 11.)] {
        let tr = LayerStack::new(&rig, &[item])
            .unwrap()
            .compose_node(20, base)
            .unwrap();
        assert_eq!(tr.translation, expected * Vec3::X);
    }
    assert!(Sample::at(&sampler, f32::NAN).is_err());
    assert_eq!(clip.current_time, 0.);
}

#[test]
fn unrelated_rigs_and_nonfinite_inputs_are_rejected_before_indexing() {
    let (a, b) = (rig(), rig());
    let clip = Timeline::default();
    let sa = a.bind_clip(&clip).unwrap();
    let sb = b.bind_clip(&clip).unwrap();
    let mask = BoneMask::new(&b, 1.).unwrap();
    for bad in [
        layer(&sb),
        Layer {
            mask: Some(&mask),
            ..layer(&sa)
        },
        Layer {
            blend: Blend::Additive(Sample::at(&sb, 0.).unwrap()),
            ..layer(&sa)
        },
        Layer {
            weight: f32::INFINITY,
            ..layer(&sa)
        },
    ] {
        assert!(LayerStack::new(&a, &[bad]).is_err());
    }
    let stack = LayerStack::new(&a, &[]).unwrap();
    assert!(
        stack
            .compose_node(20, Transform::from_rotation(Quat::from_array([0.; 4])))
            .is_err()
    );
}

#[test]
fn zero_scale_reference_fails_only_for_active_undefined_ratios_and_recovers() {
    let rig = rig_with(
        Transform::from_scale(Vec3::new(0., 2., 3.)),
        Transform::IDENTITY,
    );
    let mut scale = vector(20, Vec3::new(0., 4., 3.));
    scale.add_keyframe(1., Vec3::ONE);
    let clip = Timeline {
        scale_tracks: vec![scale],
        ..Default::default()
    };
    let sampler = rig.bind_clip(&clip).unwrap();
    let active = Layer {
        blend: Blend::AdditiveRest,
        ..layer(&sampler)
    };
    let bad = Layer {
        sample: Sample::at(&sampler, 1.).unwrap(),
        ..active
    };
    let mut out = vec![Transform::IDENTITY];
    let mut gpu = GpuLayers::default();
    let layers = [bad];
    let stack = LayerStack::new(&rig, &layers).unwrap();
    assert!(stack.compose_locals(&mut out).is_err());
    assert!(out.is_empty());
    assert!(gpu.prepare(&stack).is_err());
    assert!(gpu.operations.is_empty() && gpu.locals.is_empty());
    let layers = [Layer { weight: 0., ..bad }, active];
    let stack = LayerStack::new(&rig, &layers).unwrap();
    stack.compose_locals(&mut out).unwrap();
    assert_eq!(out[rig.index[&20]].scale, Vec3::new(0., 4., 3.));
    assert!(
        stack
            .compose_node(20, Transform::from_scale(Vec3::splat(f32::MAX)))
            .is_err()
    );
}

#[test]
fn gpu_rows_are_layer_major_and_keep_channel_coverage_and_reference_fallback() {
    let rig = rig();
    let clip = Timeline {
        position_tracks: vec![vector(20, 5. * Vec3::X)],
        ..Default::default()
    };
    let blank = Timeline::default();
    let sampler = rig.bind_clip(&clip).unwrap();
    let reference = rig.bind_clip(&blank).unwrap();
    let mut mask = BoneMask::new(&rig, 0.).unwrap();
    mask.set(20, 0.5).unwrap();
    let layers = [
        layer(&sampler),
        Layer {
            mask: Some(&mask),
            weight: 0.5,
            blend: Blend::Additive(Sample::at(&reference, 0.).unwrap()),
            ..layer(&sampler)
        },
    ];
    let stack = LayerStack::new(&rig, &layers).unwrap();
    let mut gpu = GpuLayers::default();
    gpu.prepare(&stack).unwrap();
    let n = rig.nodes.len();
    let i = rig.index[&20];
    assert_eq!(gpu.locals.len(), n);
    assert_eq!(gpu.operations.len(), 2 * n);
    assert_eq!(std::mem::size_of_val(&gpu.locals[0]), 48);
    assert_eq!(std::mem::size_of_val(&gpu.operations[0]), 64);
    assert_eq!(gpu.locals[i][0], [2., 0., 0., 0.]);
    assert_eq!(gpu.operations[i][0], [5., 0., 0., 0.]);
    assert_eq!(gpu.operations[i][3], [1., 0., 0., 0.]);
    assert_eq!(gpu.operations[n + i][0], [3., 0., 0., 0.]);
    assert_eq!(gpu.operations[n + i][3], [0.25, 0., 0., 1.]);
    assert_eq!(gpu.operations[n + rig.index[&40]][3], [0.; 4]);
    let mut pose = Vec::new();
    stack.compose_locals(&mut pose).unwrap();
    assert_eq!(pose[i].translation, 5.75 * Vec3::X);
}
