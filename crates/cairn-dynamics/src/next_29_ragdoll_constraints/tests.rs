use super::*;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

const HINGE: HingeBinding = HingeBinding {
    bone: 0,
    joint: 0,
    axis: Vec3::Z,
};
const TWO: [HingeBinding; 2] = [
    HINGE,
    HingeBinding {
        bone: 1,
        joint: 1,
        axis: Vec3::Y,
    },
];

fn motors() -> ActiveRagdoll {
    let mut ragdoll = ActiveRagdoll::new();
    for name in ["elbow", "wrist"] {
        ragdoll.add_joint(RagdollJoint::new(name, -1.5, 1.5, 80.0, 12.0));
    }
    ragdoll
}

fn bind(
    ragdoll: &ActiveRagdoll,
    parents: &[Option<usize>],
    bindings: &[HingeBinding],
) -> Result<RagdollAdapter, PoseError> {
    let rest = vec![Quat::IDENTITY; parents.len()];
    RagdollAdapter::bind(ragdoll, parents, Rotations::Local(&rest), bindings)
}

fn near(a: f32, b: f32) {
    assert!((a - b).abs() < 2e-5, "{a} != {b}");
}

#[test]
fn animated_parent_motion_cancels_and_swing_is_removed_before_motor_tracking() {
    let mut ragdoll = motors();
    let rest_parent = Quat::from_rotation_y(-0.9);
    let rest_child = Quat::from_rotation_x(0.7);
    let mut adapter = RagdollAdapter::bind(
        &ragdoll,
        &[Some(1), None],
        Rotations::Model(&[rest_parent * rest_child, rest_parent]),
        &[HingeBinding {
            axis: Vec3::Z * 8.0,
            ..HINGE
        }],
    )
    .unwrap();
    let parent = Quat::from_rotation_y(1.1);
    let child = rest_child * Quat::from_rotation_x(0.8) * Quat::from_rotation_z(-0.6);
    for sign in [-1.0, 1.0] {
        let model = [(parent * child) * (sign * 2.0), parent * 3.0];
        assert_eq!(
            adapter.set_targets(&mut ragdoll, Rotations::Model(&model)),
            Ok(0)
        );
        near(ragdoll.joints[0].target_angle, -0.6);
    }
    adapter
        .set_targets(&mut ragdoll, Rotations::Local(&[child, parent]))
        .unwrap();
    near(ragdoll.joints[0].target_angle, -0.6);
    assert_eq!(ragdoll.joints[1].target_angle, 0.0);
}

#[test]
fn follows_continuous_turns_across_pi_and_clamps_to_the_active_interval() {
    let mut ragdoll = motors();
    ragdoll.joints[0] = RagdollJoint::new("elbow", -TAU, TAU, 1.0, 1.0).with_target(3.0);
    let mut adapter = bind(&ragdoll, &[None], &[HINGE]).unwrap();
    for angle in [3.12, PI, 3.15, 3.2, 3.0] {
        adapter
            .set_targets(
                &mut ragdoll,
                Rotations::Local(&[-Quat::from_rotation_z(angle)]),
            )
            .unwrap();
        near(ragdoll.joints[0].target_angle, angle);
    }
    ragdoll.joints[0].min_angle = 0.0;
    ragdoll.joints[0].max_angle = 1.5;
    for (sample, expected) in [(1.9, 1.5), (-0.4, 0.0)] {
        adapter
            .set_targets(
                &mut ragdoll,
                Rotations::Local(&[Quat::from_rotation_z(sample)]),
            )
            .unwrap();
        near(ragdoll.joints[0].target_angle, expected);
    }
}

#[test]
fn undefined_twist_keeps_last_target_without_disturbing_other_motors() {
    let mut ragdoll = motors();
    ragdoll.joints[0].target_angle = 0.54;
    let mut adapter = bind(&ragdoll, &[Some(1), None], &TWO).unwrap();
    let animated = [Quat::from_rotation_x(PI), Quat::from_rotation_y(-1.0)];
    assert_eq!(
        adapter.set_targets(&mut ragdoll, Rotations::Local(&animated)),
        Ok(1)
    );
    near(ragdoll.joints[0].target_angle, 0.54);
    near(ragdoll.joints[1].target_angle, -1.0);
}

#[test]
fn invalid_hierarchies_or_conflicting_writers_fail_at_bind_time() {
    let ragdoll = motors();
    let parents = [Some(1), None];
    let bad = |p: &[Option<usize>], b: &[HingeBinding]| bind(&ragdoll, p, b).unwrap_err();
    assert_eq!(bad(&[Some(1), Some(0)], &TWO), PoseError::Cycle { bone: 0 });
    assert_eq!(
        bad(&[Some(2), None], &TWO),
        PoseError::InvalidParent { bone: 0, parent: 2 }
    );
    assert_eq!(
        bad(&parents, &[HINGE, HingeBinding { joint: 1, ..HINGE }]),
        PoseError::DuplicateBone { bone: 0 }
    );
    assert_eq!(
        bad(&parents, &[HINGE, HingeBinding { bone: 1, ..HINGE }]),
        PoseError::DuplicateJoint { joint: 0 }
    );
    assert_eq!(
        bad(&parents, &[HingeBinding { joint: 2, ..HINGE }]),
        PoseError::InvalidJoint { joint: 2 }
    );
    assert_eq!(
        bad(&parents, &[HingeBinding { bone: 2, ..HINGE }]),
        PoseError::InvalidBone { bone: 2 }
    );
    for axis in [Vec3::ZERO, Vec3::NAN, Vec3::splat(f32::MAX)] {
        assert_eq!(
            bad(&parents, &[HingeBinding { axis, ..HINGE }]),
            PoseError::InvalidAxis { bone: 0 }
        );
    }
}

#[test]
fn invalid_late_input_is_atomic_in_both_directions() {
    let mut ragdoll = motors();
    let mut adapter = bind(&ragdoll, &[None, Some(0)], &TWO).unwrap();
    let invalid = [
        Quat::from_rotation_z(0.7),
        Quat::from_xyzw(0.0, 0.0, 0.0, 0.0),
    ];
    assert_eq!(
        adapter.set_targets(&mut ragdoll, Rotations::Local(&invalid)),
        Err(PoseError::InvalidRotation { bone: 1 })
    );
    assert_eq!(ragdoll.joints[0].target_angle, 0.0);
    let mut local = invalid;
    assert_eq!(
        adapter.apply_local(&ragdoll, &mut local, 1.0),
        Err(PoseError::InvalidRotation { bone: 1 })
    );
    assert_eq!(local, invalid);

    let mut local = [Quat::from_rotation_z(0.7), Quat::IDENTITY];
    let before = local;
    assert_eq!(
        adapter.apply_local(&ragdoll, &mut local, f32::NAN),
        Err(PoseError::InvalidWeight)
    );
    assert!(matches!(
        adapter.apply_local(&ragdoll, &mut local[..1], 1.0),
        Err(PoseError::Length { .. })
    ));
    ragdoll.joints[1].angle = f32::NAN;
    assert_eq!(
        adapter.apply_local(&ragdoll, &mut local, 1.0),
        Err(PoseError::InvalidMotor { joint: 1 })
    );
    ragdoll.joints[1].min_angle = 8.0;
    assert_eq!(
        adapter.set_targets(&mut ragdoll, Rotations::Local(&local)),
        Err(PoseError::InvalidMotor { joint: 1 })
    );
    assert_eq!(ragdoll.joints[0].target_angle, 0.0);
    ragdoll.joints.swap(0, 1);
    assert_eq!(
        adapter.apply_local(&ragdoll, &mut local, 1.0),
        Err(PoseError::InvalidJoint { joint: 0 })
    );
    assert_eq!(local, before);
}

#[test]
fn blending_is_sparse_shortest_arc_and_uses_absolute_rest_rotation() {
    let mut ragdoll = motors();
    ragdoll.joints[0].angle = FRAC_PI_2;
    ragdoll.joints[0].max_angle = 1.0;
    let rest = Quat::from_rotation_x(0.8);
    let adapter = RagdollAdapter::bind(
        &ragdoll,
        &[None, None],
        Rotations::Local(&[rest, Quat::IDENTITY]),
        &[HINGE],
    )
    .unwrap();
    let mut local = [-rest, Quat::from_rotation_x(-0.24)];
    let before = local;
    adapter.apply_local(&ragdoll, &mut local, 0.0).unwrap();
    assert_eq!(local, before);
    adapter.apply_local(&ragdoll, &mut local, 0.5).unwrap();
    near(local[0].dot(rest * Quat::from_rotation_z(0.5)).abs(), 1.0);
    assert_eq!(local[1], before[1]);
    for _ in 0..100 {
        adapter.apply_local(&ragdoll, &mut local, 1.0).unwrap();
    }
    near(local[0].dot(rest * Quat::from_rotation_z(1.0)).abs(), 1.0);
    near(local[0].length(), 1.0);
    assert_eq!(local[1], before[1]);
}

#[test]
fn packed_skeleton_index_is_independent_of_motor_index() {
    let mut ragdoll = motors();
    ragdoll.joints[0].angle = 0.4;
    let adapter = bind(
        &ragdoll,
        &[None, Some(0)],
        &[HingeBinding { bone: 1, ..HINGE }],
    )
    .unwrap();
    let mut updates = adapter.updates(&ragdoll, 0.25).unwrap();
    assert_eq!(updates.len(), 1);
    let update = updates.next().unwrap();
    let words = update.gpu_words();
    assert_eq!(&words[4..], &[1, 0.25_f32.to_bits(), 0, 0]);
    assert_eq!(&words[..4], &update.rotation().to_array().map(f32::to_bits));
    near(update.rotation().dot(Quat::from_rotation_z(0.4)), 1.0);
    assert_eq!(update.bone(), 1);
}

#[test]
fn tiny_errors_at_full_turn_stops_do_not_trigger_a_revolution() {
    let mut ragdoll = motors();
    ragdoll.joints[0] = RagdollJoint::new("elbow", 0.0, TAU, 1.0, 1.0);
    let mut adapter = bind(&ragdoll, &[None], &[HINGE]).unwrap();
    for (limit, error) in [(0.0, -1e-5), (TAU, 1e-5)] {
        ragdoll.joints[0].target_angle = limit;
        let pose = [Quat::from_rotation_z(limit + error)];
        adapter
            .set_targets(&mut ragdoll, Rotations::Local(&pose))
            .unwrap();
        assert_eq!(ragdoll.joints[0].target_angle, limit);
    }
}

#[test]
fn ambiguous_half_turn_respects_one_sided_hinges_for_either_quaternion_sign() {
    let mut ragdoll = motors();
    let mut adapter = bind(&ragdoll, &[None], &[HINGE]).unwrap();
    for (lo, hi, expected) in [(0.0, 1.5, 1.5), (-1.5, 0.0, -1.5)] {
        for q in [Quat::from_rotation_z(PI), -Quat::from_rotation_z(PI)] {
            ragdoll.joints[0] = RagdollJoint::new("elbow", lo, hi, 1.0, 1.0);
            adapter
                .set_targets(&mut ragdoll, Rotations::Local(&[q]))
                .unwrap();
            near(ragdoll.joints[0].target_angle, expected);
        }
    }
}
