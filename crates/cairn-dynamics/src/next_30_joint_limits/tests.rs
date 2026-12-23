use super::*;
use crate::joint::{BallSocketJoint, DistanceSpringJoint, FixedJoint, HingeJoint, JointSolver};
use crate::physics_runtime::{PhysicsRuntime, Rigidbody};

const DT: f32 = 1.0 / 60.0;

fn pin(a: usize, b: usize) -> Joint {
    Joint::BallSocket(BallSocketJoint::new(a, b, Vec3::ZERO, Vec3::ZERO, 0.0))
}

fn hinge() -> HingeJoint {
    HingeJoint::new(0, 1, Vec3::ZERO, Vec3::ZERO, Vec3::Y, Vec3::Y).with_limits(-0.35, 0.6)
}

fn fixed_at(x: f32) -> JointBody {
    JointBody::static_at(Vec3::X * x, Quat::IDENTITY)
}

#[test]
fn pin_uses_inverse_mass_and_stops_on_first_converged_sweep() {
    let mut bodies = [
        JointBody::dynamic(Vec3::ZERO, 3.0),
        JointBody::dynamic(Vec3::X * 4.0, 1.0),
    ];
    let mut solver = JointSolver::new();
    solver.add_joint(pin(1, 0));
    let report = JointPass::default()
        .project(solver.joints(), &mut bodies, DT, Settings::default())
        .unwrap();
    assert_eq!(report.iterations, 1);
    assert!(report.converged);
    assert_eq!(bodies[0].position, Vec3::X);
    assert_eq!(bodies[1].position, Vec3::X);
}

#[test]
fn hinge_limits_both_directions_with_a_nonzero_local_pivot() {
    let mut pass = JointPass::default();
    for (start, expected) in [(1.3, 0.6), (-1.2, -0.35)] {
        let mut h = hinge();
        h.anchor_b = Vec3::X;
        let mut bodies = [
            fixed_at(0.0),
            JointBody::new(Vec3::ZERO, Quat::from_rotation_y(start), 1.0, Vec3::ONE),
        ];
        let report = pass
            .project(
                &[Joint::Hinge(h)],
                &mut bodies,
                DT,
                Settings {
                    max_iterations: 32,
                    ..Settings::default()
                },
            )
            .unwrap();
        assert!(report.converged, "{report:?}");
        assert!(bodies[1].local_to_world(h.anchor_b).length() <= 1e-4);
        assert!((h.current_angle(&bodies[0], &bodies[1]) - expected).abs() <= 1e-3);
        assert_eq!(bodies[0], fixed_at(0.0));
    }
}

#[test]
fn independent_tolerances_and_zero_budget_are_non_mutating() {
    let mut bodies = [
        fixed_at(0.0),
        JointBody::new(Vec3::X * 0.01, Quat::from_rotation_y(0.62), 1.0, Vec3::ONE),
    ];
    let before = bodies;
    let mut pass = JointPass::default();
    let joints = [Joint::Hinge(hinge())];
    let relaxed = Settings {
        position_tolerance: 0.01,
        angle_tolerance: 0.03,
        max_iterations: 8,
    };
    let report = pass.project(&joints, &mut bodies, DT, relaxed).unwrap();
    assert!(report.converged);
    assert_eq!(report.iterations, 0);
    assert_eq!(bodies, before);
    for settings in [
        Settings {
            position_tolerance: 0.001,
            max_iterations: 0,
            ..relaxed
        },
        Settings {
            angle_tolerance: 0.001,
            max_iterations: 0,
            ..relaxed
        },
    ] {
        let report = pass.project(&joints, &mut bodies, DT, settings).unwrap();
        assert!(!report.converged);
        assert_eq!(report.iterations, 0);
        assert!((report.max_angle_error - 0.02).abs() < 1e-5);
        assert_eq!(bodies, before);
    }
}

#[test]
fn hinge_axis_alignment_counts_even_with_free_twist_and_coincident_anchors() {
    let mut h = hinge();
    h.limits = None;
    let mut bodies = [
        fixed_at(0.0),
        JointBody::new(
            Vec3::ZERO,
            Quat::from_rotation_x(std::f32::consts::PI),
            1.0,
            Vec3::ONE,
        ),
    ];
    let r = JointPass::default()
        .project(&[Joint::Hinge(h)], &mut bodies, DT, Settings::default())
        .unwrap();
    assert!(r.iterations >= 1 && r.converged);
    assert!(bodies[1].world_dir(Vec3::Y).dot(Vec3::Y) > 0.9999);
}

#[test]
fn tight_alignment_tolerance_resolves_sub_milliradian_swing_without_locking_twist() {
    let h = hinge();
    let settings = Settings {
        angle_tolerance: 1e-5,
        ..Settings::default()
    };
    let mut pass = JointPass::default();
    for tilt in [0.001, 0.0004, 0.0003, 0.00015, 0.0001, -0.00005] {
        let mut bodies = [
            fixed_at(0.0),
            JointBody::new(
                Vec3::ZERO,
                Quat::from_rotation_x(tilt) * Quat::from_rotation_y(0.2),
                1.0,
                Vec3::ONE,
            ),
        ];
        let report = pass
            .project(&[Joint::Hinge(h)], &mut bodies, DT, settings)
            .unwrap();
        assert!(report.converged, "tilt={tilt}, {report:?}");
        assert!((h.current_angle(&bodies[0], &bodies[1]) - 0.2).abs() < 1e-5);
    }
}

#[test]
fn position_tolerance_holds_while_stop_is_active() {
    let mut bodies = [
        fixed_at(0.0),
        JointBody::new(
            Vec3::X * 0.00005,
            Quat::from_rotation_y(1.0),
            1.0,
            Vec3::ONE,
        ),
    ];
    let initial = bodies[1].position;
    let report = JointPass::default()
        .project(
            &[Joint::Hinge(hinge())],
            &mut bodies,
            DT,
            Settings::default(),
        )
        .unwrap();
    assert!(report.converged);
    assert_eq!(bodies[1].position, initial);
}

#[test]
fn shared_body_is_measured_after_the_last_projection_and_respects_hard_cap() {
    // Incompatible pins. Each pin alone is exact immediately after it runs.
    let mut bodies = [fixed_at(0.0), JointBody::default(), fixed_at(2.0)];
    let r = JointPass::default()
        .project(
            &[pin(0, 1), pin(1, 2)],
            &mut bodies,
            DT,
            Settings {
                max_iterations: u32::MAX,
                ..Settings::default()
            },
        )
        .unwrap();
    assert_eq!(r.iterations, MAX_ITERATIONS);
    assert!(!r.converged);
    assert_eq!(r.max_position_error, 2.0);
    assert_eq!(bodies[0], fixed_at(0.0));
    assert_eq!(bodies[2], fixed_at(2.0));
}

#[test]
fn compliant_spring_matches_existing_xpbd_and_resets_on_next_step() {
    let mut solver = JointSolver::new();
    solver.add_joint(Joint::DistanceSpring(DistanceSpringJoint::new(
        0,
        1,
        Vec3::ZERO,
        Vec3::ZERO,
        1.0,
        DT * DT,
    )));
    let mut bodies = [fixed_at(0.0), JointBody::dynamic(Vec3::X * 5.0, 1.0)];
    let mut expected = bodies;
    let mut pass = JointPass::default();
    for x in [3.0, 2.0] {
        solver.solve(&mut expected, DT, 8);
        let report = pass
            .project(solver.joints(), &mut bodies, DT, Settings::default())
            .unwrap();
        assert!(!report.converged);
        assert_eq!(bodies, expected);
        assert!((bodies[1].position.x - x).abs() < 1e-5);
    }
}

#[test]
fn disabled_rows_do_not_prevent_convergence_and_weld_uses_shortest_angle() {
    let mut bodies = [
        fixed_at(0.0),
        JointBody::new(Vec3::X, -Quat::from_rotation_z(0.7), 1.0, Vec3::ONE),
    ];
    let weld = FixedJoint::new(0, 1, Vec3::ZERO, Vec3::ZERO, Quat::IDENTITY)
        .with_compliance(f32::INFINITY, 0.0);
    let report = JointPass::default()
        .project(&[Joint::Fixed(weld)], &mut bodies, DT, Settings::default())
        .unwrap();
    assert!(report.converged);
    assert_eq!(report.iterations, 1);
    assert_eq!(bodies[1].position, Vec3::X);
    assert!(bodies[1].rotation.w.abs() > 0.9999);
}

#[test]
fn invalid_input_or_overflow_cannot_partially_change_poses() {
    let mut pass = JointPass::default();
    let mut bodies = [fixed_at(1.0), JointBody::default()];
    let before = bodies;
    let settings = Settings::default();
    let mut h = hinge();
    h.limits = Some((1.0, -1.0));
    for bad in [pin(0, 0), pin(1, usize::MAX), Joint::Hinge(h)] {
        assert_eq!(
            pass.project(&[pin(0, 1), bad], &mut bodies, DT, settings),
            Err(SolveError::InvalidJoint(1))
        );
    }
    for dt in [0.0, f32::NAN, f32::INFINITY, -DT] {
        assert_eq!(
            pass.project(&[pin(0, 1)], &mut bodies, dt, settings),
            Err(SolveError::InvalidStep)
        );
    }
    assert_eq!(
        pass.project(
            &[pin(0, 1)],
            &mut bodies,
            DT,
            Settings {
                angle_tolerance: f32::NAN,
                ..settings
            }
        ),
        Err(SolveError::InvalidSettings)
    );
    assert_eq!(bodies, before);
    bodies[1].position = Vec3::X * f32::MAX;
    assert_eq!(
        pass.project(&[pin(0, 1)], &mut bodies, DT, settings),
        Err(SolveError::NonFiniteResult(0))
    );
    assert_eq!(bodies[1].position.x, f32::MAX);
}

#[test]
fn runtime_follows_kinematic_anchor_and_corrects_predicted_velocity() {
    let mut runtime = PhysicsRuntime::default();
    let mut kinematic = Rigidbody::new_kinematic(Vec3::ZERO, Vec3::splat(0.1));
    kinematic.linear_velocity = Vec3::X;
    let a = runtime.add_body(kinematic);
    let mut moving = Rigidbody::new_dynamic(Vec3::X * DT, Vec3::splat(0.1), 1.0);
    moving.linear_velocity = Vec3::X;
    let b = runtime.add_body(moving);
    let mut slots = [
        RuntimeBody {
            id: a,
            rotation: Quat::IDENTITY,
            inv_inertia: Vec3::ONE,
        },
        RuntimeBody {
            id: b,
            rotation: Quat::from_rotation_y(1.2),
            inv_inertia: Vec3::ONE,
        },
    ];
    let original_a = runtime.get_body(a).unwrap().clone();
    let report = JointPass::default()
        .project_runtime(
            &mut runtime,
            &mut slots,
            &[Joint::Hinge(hinge())],
            Settings::default(),
        )
        .unwrap();
    assert!(report.converged);
    assert_eq!(runtime.get_body(a).unwrap(), &original_a);
    assert_eq!(slots[0].rotation, Quat::IDENTITY);
    assert!(slots[1].rotation.angle_between(Quat::from_rotation_y(0.6)) < 1e-3);
    let corrected = runtime.get_body(b).unwrap();
    assert_eq!(corrected.position, Vec3::ZERO);
    assert!(corrected.linear_velocity.length() < 1e-5);
}

#[test]
fn runtime_rejects_duplicate_disabled_and_removed_bodies_before_writeback() {
    let mut runtime = PhysicsRuntime::default();
    let a = runtime.add_body(Rigidbody::new_dynamic(Vec3::X, Vec3::ONE, 1.0));
    let b = runtime.add_body(Rigidbody::new_static(Vec3::ZERO, Vec3::ONE));
    let slot = RuntimeBody {
        id: a,
        rotation: Quat::IDENTITY,
        inv_inertia: Vec3::ONE,
    };
    let mut slots = [slot, slot];
    let mut pass = JointPass::default();
    for case in 0..3 {
        if case == 1 {
            slots[1].id = b;
            runtime.get_body_mut(b).unwrap().enabled = false;
        } else if case == 2 {
            runtime.remove_body(b);
        }
        assert_eq!(
            pass.project_runtime(&mut runtime, &mut slots, &[pin(0, 1)], Settings::default()),
            Err(SolveError::InvalidBody(1))
        );
        assert_eq!(runtime.get_body(a).unwrap().position, Vec3::X);
    }
}

#[test]
fn diagnostic_records_match_wgsl_layout_and_signed_stops() {
    use diagnostics::*;
    let p = pack_pose(&fixed_at(3.0));
    let j = pack_joint(&Joint::Hinge(hinge()), Settings::default()).unwrap();
    assert_eq!(std::mem::size_of_val(&p), 32);
    assert_eq!(std::mem::size_of_val(&j), 112);
    assert_eq!(p[0], [3.0, 0.0, 0.0, 0.0]);
    assert_eq!(p[1], [0.0, 0.0, 0.0, 1.0]);
    assert_eq!(j[0], [0, 1, 7, 0]);
    assert_eq!(f32::from_bits(j[3][3]), -0.35);
    assert_eq!(f32::from_bits(j[4][3]), 0.6);
    assert!(pack_joint(&pin(0, 0), Settings::default()).is_none());
}
