use super::*;
use std::f32::consts::{FRAC_PI_2, FRAC_PI_4};

fn close(a: Vec3, b: Vec3) {
    assert!(a.distance(b) < 2e-5, "{a:?} vs {b:?}");
}

fn position(m: Mat4) -> Vec3 {
    m.w_axis.truncate()
}

fn straight(a: f32, b: f32) -> [Mat4; 3] {
    [Vec3::ZERO, Vec3::X * a, Vec3::X * (a + b)].map(Mat4::from_translation)
}

fn solve(pose: [Mat4; 3], target: LimbTarget) -> LimbSolution {
    solve_limb(pose, target, LimbLimits::default()).unwrap()
}

#[test]
fn hand_reaches_and_elbow_follows_either_pole() {
    let pose = straight(1., 1.);
    for sign in [-1., 1.] {
        let target = LimbTarget {
            pole: Some(Vec3::Z * sign),
            ..LimbTarget::new(Vec3::X * 1.2)
        };
        let result = solve(pose, target);
        close(result.mid, Vec3::new(0.6, 0., sign * 0.8));
        close(result.end, target.position);
        close(position(result.corrections[0] * pose[0]), Vec3::ZERO);
        close(position(result.corrections[1] * pose[1]), result.mid);
        close(position(result.corrections[2] * pose[2]), result.end);
        assert!(result.position_error < 2e-5);
    }
}

#[test]
fn foot_contact_keeps_offset_and_aligns_sole_on_a_slope() {
    let pose = [Vec3::Y * 2., Vec3::Y, Vec3::ZERO].map(Mat4::from_translation);
    let normal = Vec3::new(1., 2., 0.).normalize();
    let point = Vec3::new(0., 0.25, 0.25);
    let reference = Quat::from_rotation_y(0.65);
    let mut target = LimbTarget::contact(point, 3. * normal, 0.12, reference, Vec3::Y).unwrap();
    target.pole = Some(Vec3::Z + Vec3::Y);
    let solved = solve(pose, target);
    let ankle = solved.corrections[2] * pose[2];
    close(ankle.transform_vector3(Vec3::Y), normal);
    close(ankle.transform_point3(-0.12 * Vec3::Y), point);
    close(
        ankle.transform_vector3(Vec3::Z),
        target.rotation.unwrap() * Vec3::Z,
    );
    assert!(solved.mid.z > 0.3);
}

#[test]
fn straight_folded_and_unreachable_goals_preserve_lengths() {
    for (a, b, x, expected) in [
        (1., 1., 8., 2.),
        (1., 1., -8., -2.),
        (1., 1., 0., 0.),
        (1., 0.5, 0., 0.5),
        (0.5, 1., 0.2, 0.5),
    ] {
        let result = solve(straight(a, b), LimbTarget::new(Vec3::X * x));
        close(result.end, Vec3::X * expected);
        assert!((result.mid.length() - a).abs() < 2e-5);
        assert!((result.mid.distance(result.end) - b).abs() < 2e-5);
        assert!((result.position_error - (x - expected).abs()).abs() < 2e-5);
    }
}

#[test]
fn collinear_hint_uses_animated_knee_and_singular_pose_is_deterministic() {
    let input = [Vec3::ZERO, Vec3::new(0.6, -0.8, 0.), Vec3::X * 1.2].map(Mat4::from_translation);
    let target = LimbTarget {
        pole: Some(Vec3::X),
        ..LimbTarget::new(Vec3::X * 1.2)
    };
    close(solve(input, target).mid, position(input[1]));
    let a = solve(straight(1., 1.), target);
    let b = solve(straight(1., 1.), target);
    assert_eq!(a.corrections, b.corrections);
    close(a.end, target.position);
    let folded = [
        Mat4::IDENTITY,
        Mat4::from_translation(Vec3::Y),
        Mat4::IDENTITY,
    ];
    close(solve(folded, LimbTarget::new(Vec3::ZERO)).mid, Vec3::Y);
}

#[test]
fn hard_flexion_stops_and_swing_cone_leave_a_measurable_residual() {
    let limits = LimbLimits {
        min_flexion: FRAC_PI_4,
        max_flexion: FRAC_PI_2,
        ..Default::default()
    };
    for (x, flex) in [
        (0., FRAC_PI_2),
        (1., FRAC_PI_2),
        (2.9, FRAC_PI_4),
        (9., FRAC_PI_4),
    ] {
        let r = solve_limb(straight(1., 2.), LimbTarget::new(Vec3::X * x), limits).unwrap();
        assert!((r.flexion - flex).abs() < 2e-5);
        close(r.end, Vec3::X * (5. + 4. * flex.cos()).sqrt());
        assert!(r.position_error > 0.);
    }
    let limits = LimbLimits {
        max_root_swing: 0.15,
        ..limits
    };
    let r = solve_limb(straight(1., 1.), LimbTarget::new(-Vec3::X * 5.), limits).unwrap();
    assert!((r.mid.x - 0.15_f32.cos()).abs() < 2e-5);
    assert!((r.flexion - FRAC_PI_4).abs() < 2e-5);
}

#[test]
fn independent_weights_and_wrist_limit() {
    let pose = straight(1., 1.);
    let mut target = LimbTarget {
        position_weight: 0.,
        rotation: Some(-Quat::from_rotation_y(FRAC_PI_2)),
        rotation_weight: 0.,
        ..LimbTarget::new(Vec3::Y)
    };
    let off = solve(pose, target);
    assert_eq!(off.corrections, [Mat4::IDENTITY; 3]);
    target.rotation_weight = 0.5;
    let wrist = solve(pose, target);
    close(wrist.end, Vec3::X * 2.);
    close(
        wrist.corrections[2].transform_vector3(Vec3::X),
        Quat::from_rotation_y(FRAC_PI_4) * Vec3::X,
    );
    let limit = LimbLimits {
        max_end_rotation: 0.2,
        ..Default::default()
    };
    let locked = solve_limb(pose, target, limit).unwrap();
    close(
        locked.corrections[2].transform_vector3(Vec3::X),
        Quat::from_rotation_y(0.2) * Vec3::X,
    );
    target.position_weight = 0.5;
    target.rotation_weight = 0.;
    let halfway = solve(pose, target);
    close(halfway.end, Vec3::new(1., 0.5, 0.));
    assert_eq!(halfway.corrections[2], halfway.corrections[1]);
}

#[test]
fn unsorted_nodes_helpers_and_descendants_receive_one_correction_each() {
    // 4->2->5->0->1->3, with 6 branching from 2 and another tree at 7.
    let parents = [
        Some(5),
        Some(0),
        Some(4),
        Some(1),
        None,
        Some(2),
        Some(2),
        None,
    ];
    let binding = LimbBinding::bind([2, 0, 1], &parents, &[4, 7, 2, 5, 6, 0, 1, 3]).unwrap();
    assert_eq!(binding.regions(), &[2, 3, 1, 3, 0, 1, 1, 0]);
    let frame = Mat4::from_scale_rotation_translation(
        Vec3::splat(1.5),
        Quat::from_rotation_y(0.8),
        Vec3::new(2., -3., 4.),
    );
    let mut globals = [
        Vec3::X,
        Vec3::X * 2.,
        Vec3::ZERO,
        Vec3::X * 2. + Vec3::Y * 0.2,
        -Vec3::Y,
        Vec3::X * 0.4,
        Vec3::Z * 0.1,
        Vec3::Z * 7.,
    ]
    .map(|p| frame * Mat4::from_translation(p));
    let before = globals;
    let target = LimbTarget {
        pole: Some(frame.transform_point3(Vec3::Z)),
        rotation: Some(Quat::from_rotation_x(0.4)),
        ..LimbTarget::new(frame.transform_point3(Vec3::new(1., 1., 0.)))
    };
    let cpu = binding
        .apply(&mut globals, target, LimbLimits::default())
        .unwrap();
    close(position(globals[1]), target.position);
    close(position(globals[0]), cpu.mid);
    close(position(globals[2]), position(before[2]));
    close(
        position(globals[3]),
        target.position + target.rotation.unwrap() * (Vec3::Y * 0.3),
    );
    for i in [3, 5, 6] {
        let parent = parents[i].unwrap();
        assert!(
            (globals[parent].inverse() * globals[i])
                .abs_diff_eq(before[parent].inverse() * before[i], 2e-5)
        );
    }
    assert_eq!(globals[4], before[4]);
    assert_eq!(globals[7], before[7]);

    // Emulate the compute shader's region dispatch on the independently solved frame.
    let gpu_input = binding
        .solve(&before, target, LimbLimits::default())
        .unwrap();
    assert_eq!(std::mem::size_of_val(&gpu_input.corrections), 192);
    for (i, &region) in binding.regions().iter().enumerate() {
        let mut m = before[i];
        if region != 0 {
            let columns = gpu_input.corrections[region as usize - 1].to_cols_array();
            m = Mat4::from_cols_array(&columns) * m;
        }
        assert_eq!(globals[i], m);
    }
}

#[test]
fn bad_ancestry_or_incomplete_traversal_is_rejected() {
    let parents = [None, Some(0), Some(1), Some(0)];
    for ids in [[1, 2, 3], [0, 1, 1], [0, 3, 2], [0, 1, 9], [2, 1, 0]] {
        assert!(LimbBinding::bind(ids, &parents, &[0, 1, 2, 3]).is_err());
    }
    for order in [[1, 0, 2, 3], [0, 1, 2, 2], [0, 1, 2, 4]] {
        assert!(LimbBinding::bind([0, 1, 2], &parents, &order).is_err());
    }
    assert!(LimbBinding::bind([0, 1, 2], &parents, &[0, 1, 2]).is_err());
}

#[test]
fn invalid_data_never_partially_changes_the_buffer() {
    let binding =
        LimbBinding::bind([0, 1, 2], &[None, Some(0), Some(1), Some(2)], &[0, 1, 2, 3]).unwrap();
    let [a, b, c] = straight(1., 1.);
    let mut pose = [a, b, c, Mat4::IDENTITY];
    let before = pose;
    let goal = LimbTarget::new(Vec3::Y);
    let limits = LimbLimits::default();
    for bad in [
        LimbTarget::new(Vec3::NAN),
        LimbTarget {
            pole: Some(Vec3::splat(f32::INFINITY)),
            ..goal
        },
        LimbTarget {
            rotation: Some(Quat::from_xyzw(0., 0., 0., 0.)),
            ..goal
        },
        LimbTarget {
            position_weight: -0.01,
            ..goal
        },
        LimbTarget {
            rotation_weight: f32::NAN,
            ..goal
        },
    ] {
        assert_eq!(
            binding.apply(&mut pose, bad, limits).unwrap_err(),
            IkError::InvalidTarget
        );
        assert_eq!(pose, before);
    }
    for bad in [
        LimbLimits {
            min_flexion: 1.,
            max_flexion: 0.5,
            ..limits
        },
        LimbLimits {
            max_root_swing: f32::NAN,
            ..limits
        },
        LimbLimits {
            max_end_rotation: 4.,
            ..limits
        },
    ] {
        assert_eq!(
            binding.apply(&mut pose, goal, bad).unwrap_err(),
            IkError::InvalidLimits
        );
    }
    assert!(binding.apply(&mut pose[..3], goal, limits).is_err());
    assert!(solve_limb([a, a, c], goal, limits).is_err());
    assert!(
        solve_limb(
            [Mat4::from_scale(Vec3::new(1., 1., 2.)), b, c],
            goal,
            limits
        )
        .is_err()
    );
    assert!(LimbTarget::contact(Vec3::ZERO, Vec3::ZERO, 0., Quat::IDENTITY, Vec3::X).is_err());
    pose[3].x_axis.x = f32::INFINITY;
    assert_eq!(
        binding.apply(&mut pose, goal, limits).unwrap_err(),
        IkError::InvalidPose
    );
    assert_eq!(pose[..3], before[..3]);
}

#[test]
fn reach_sweep_across_character_scales_and_poles() {
    for scale in [0.001, 1., 100.] {
        for (a, b) in [(0.7, 1.2), (1., 1.), (1.2, 0.7)] {
            let pose = straight(a * scale, b * scale);
            for i in 0..64 {
                let t = (i as f32 + 0.5) / 64.;
                let direction = Vec3::new((7. * t).sin(), 2. * t - 1., (15. * t).cos()).normalize();
                let target = LimbTarget {
                    pole: Some(Vec3::new(-0.4, t, 0.2) * scale),
                    ..LimbTarget::new(direction * ((a - b).abs() + 2. * a.min(b) * t) * scale)
                };
                let r = solve(pose, target);
                assert!(
                    r.position_error < 2e-5 * scale,
                    "{scale}, {a}, {b}, {i}: {r:?}"
                );
                assert!((r.mid.length() - a * scale).abs() < 2e-5 * scale);
                assert!((r.mid.distance(r.end) - b * scale).abs() < 2e-5 * scale);
            }
        }
    }
}

#[test]
fn near_zero_reach_keeps_the_requested_bend_side() {
    let target = LimbTarget {
        pole: Some(Vec3::Y),
        ..LimbTarget::new(Vec3::X * 1e-10)
    };
    let result = solve(straight(1., 1.), target);
    close(result.end, target.position);
    close(result.mid, Vec3::Y);
}

#[test]
fn tiny_slopes_are_resolved_and_stationary_pose_does_not_pop() {
    let n = Vec3::new(0.0003, 1., 0.).normalize();
    let goal = LimbTarget::contact(Vec3::ZERO, n, 0., Quat::IDENTITY, Vec3::Y).unwrap();
    close(goal.rotation.unwrap() * Vec3::Y, n);
    let mut pose = straight(1., 1.);
    pose[1].w_axis.z = 0.0005;
    let solution = solve(pose, LimbTarget::new(position(pose[2])));
    assert_eq!(solution.corrections, [Mat4::IDENTITY; 3]);
}

#[test]
fn rotated_bent_chain_is_independent_of_rig_placement() {
    let pose = [
        Mat4::from_rotation_x(0.5),
        Mat4::from_rotation_translation(Quat::from_rotation_z(0.3), Vec3::X),
        Mat4::from_rotation_translation(Quat::from_rotation_y(-0.7), Vec3::X + Vec3::Y),
    ];
    let target = LimbTarget {
        pole: Some(Vec3::new(0., 1., -1.)),
        rotation: Some(Quat::from_rotation_z(-0.85)),
        position_weight: 0.8,
        rotation_weight: 0.7,
        ..LimbTarget::new(Vec3::new(-0.5, 0.7, 0.9))
    };
    let limits = LimbLimits {
        max_root_swing: 0.35,
        max_end_rotation: 0.3,
        ..Default::default()
    };
    let a = solve_limb(pose, target, limits).unwrap();
    let q = Quat::from_rotation_y(0.8) * Quat::from_rotation_z(-0.5);
    let frame = Mat4::from_scale_rotation_translation(Vec3::splat(1.6), q, Vec3::new(4., -7., 2.));
    let transformed = LimbTarget {
        position: frame.transform_point3(target.position),
        pole: target.pole.map(|p| frame.transform_point3(p)),
        rotation: target.rotation.map(|r| q * r),
        ..target
    };
    let b = solve_limb(pose.map(|m| frame * m), transformed, limits).unwrap();
    for (i, original) in pose.into_iter().enumerate() {
        assert!(
            (b.corrections[i] * frame * original)
                .abs_diff_eq(frame * a.corrections[i] * original, 3e-5)
        );
    }
}
