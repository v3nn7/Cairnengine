use super::*;
use crate::physics_runtime::BodyType;
use std::f32::consts::FRAC_PI_2;

fn close(a: Vec3, b: Vec3) {
    assert!(a.abs_diff_eq(b, 2.0e-5), "{a:?} != {b:?}");
}

#[test]
fn cuboid_uses_scaled_half_extents_and_inverse_mass() {
    let h = Vec3::new(1.0, 2.0, 3.0);
    let expected = Vec3::new(1.0 / 13.0, 0.1, 0.2);
    close(box_inverse_inertia(1.0 / 3.0, h), expected);
    close(box_inverse_inertia(1.0 / 3.0, 2.0 * h), 0.25 * expected);
    close(box_inverse_inertia(1.0 / 6.0, h), 0.5 * expected);
    close(
        box_inverse_inertia(1.0, Vec3::new(1.0, 1.0, 0.0)),
        Vec3::new(3.0, 3.0, 1.5),
    );
    for bad in [Vec3::ZERO, Vec3::Y, -h, Vec3::NAN, Vec3::splat(f32::MAX)] {
        assert_eq!(box_inverse_inertia(1.0, bad), Vec3::ZERO);
    }
    for bad in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        assert_eq!(box_inverse_inertia(bad, h), Vec3::ZERO);
    }
}

#[test]
fn changing_runtime_mass_or_type_keeps_pose_and_clears_locked_motion() {
    let rotation = Quat::from_rotation_x(0.4);
    let mut body = Rigidbody::new_dynamic(Vec3::ZERO, Vec3::ONE, 1.0);
    let mut spin = AngularBody::from_rigidbody(&body, rotation);
    assert!(spin.set_angular_velocity(Vec3::Y * 4.0));
    body.mass *= 2.0;
    spin.sync_rigidbody(&body);
    close(spin.angular_velocity(), Vec3::Y * 2.0);
    for (kind, enabled) in [
        (BodyType::Static, true),
        (BodyType::Kinematic, true),
        (BodyType::Dynamic, false),
    ] {
        assert!(spin.apply_torque(Vec3::Y));
        body.body_type = kind;
        body.enabled = enabled;
        spin.sync_rigidbody(&body);
        assert!(!spin.apply_torque(Vec3::X));
        assert!(!spin.apply_angular_impulse(Vec3::X));
        assert!(!spin.integrate_orientation(0.1));
        assert_eq!(spin.angular_inverse_mass(Vec3::Y, Vec3::X), 0.0);
        assert_eq!(spin.angular_velocity(), Vec3::ZERO);
        assert!(spin.rotation().abs_diff_eq(rotation, 1.0e-6));
        body.body_type = BodyType::Dynamic;
        body.enabled = true;
        spin.sync_rigidbody(&body);
        assert!(spin.integrate_momentum(0.1, 0.0));
        assert_eq!(spin.angular_momentum(), Vec3::ZERO);
    }
}

#[test]
fn torque_is_integrated_once_and_impulses_do_not_scale_with_dt() {
    let mut spin = AngularBody::new(Quat::IDENTITY, Vec3::ONE);
    assert!(spin.apply_force_at_offset(2.0 * Vec3::X, 4.0 * Vec3::Y));
    assert!(spin.apply_torque(-4.0 * Vec3::Z));
    assert!(spin.apply_impulse_at_offset(Vec3::ZERO, 20.0 * Vec3::X));
    assert!(spin.apply_impulse_at_offset(Vec3::Y, -2.0 * Vec3::X));
    close(spin.angular_momentum(), 2.0 * Vec3::Z);
    assert!(!spin.integrate_momentum(0.0, 0.0));
    assert!(spin.integrate_momentum(0.25, 0.0));
    close(spin.angular_momentum(), 3.0 * Vec3::Z);
    assert!(spin.integrate_momentum(0.25, 2.0));
    close(spin.angular_momentum(), 1.5 * Vec3::Z);
    assert!(spin.integrate_momentum(0.25, 10.0));
    assert_eq!(spin.angular_momentum(), Vec3::ZERO);
}

#[test]
fn rotated_principal_axes_and_row_weight_match_impulse_response() {
    let q = Quat::from_rotation_z(FRAC_PI_2);
    let mut spin = AngularBody::new(q, Vec3::new(0.25, 0.5, 1.0));
    assert!(spin.apply_angular_impulse(Vec3::X));
    close(spin.angular_velocity(), Vec3::X * 0.5);
    assert!(spin.set_angular_velocity(Vec3::Y));
    close(spin.angular_momentum(), 4.0 * Vec3::Y);
    let r = Vec3::new(0.3, 0.8, -1.2);
    let n = Vec3::new(-2.0, 3.0, 1.0).normalize();
    let before = spin.velocity_at_offset(r);
    let k = spin.angular_inverse_mass(r, n);
    assert!(spin.apply_impulse_at_offset(r, 2.0 * n));
    let dv = spin.velocity_at_offset(r) - before;
    assert!((n.dot(dv) - 2.0 * k).abs() < 1.0e-5);
    assert!(spin.angular_inverse_mass(r, r.normalize()) < 1.0e-10);
}

#[test]
fn off_center_contact_closes_relative_speed_and_conserves_total_momentum() {
    let mut a = Rigidbody::new_dynamic(-Vec3::X, Vec3::ONE, 2.0);
    let mut b = Rigidbody::new_dynamic(Vec3::X, Vec3::ONE, 3.0);
    a.linear_velocity = Vec3::X * 5.0;
    let mut sa = AngularBody::from_rigidbody(&a, Quat::IDENTITY);
    let mut sb = AngularBody::from_rigidbody(&b, Quat::IDENTITY);
    let point = 0.75 * Vec3::Y;
    let (ra, rb) = (point - a.position, point - b.position);
    let n = Vec3::X;
    let speed = |body: &Rigidbody, spin: &AngularBody, r| {
        n.dot(body.linear_velocity + spin.velocity_at_offset(r))
    };
    let k = a.inverse_mass()
        + b.inverse_mass()
        + sa.angular_inverse_mass(ra, n)
        + sb.angular_inverse_mass(rb, n);
    let impulse = n * ((speed(&a, &sa, ra) - speed(&b, &sb, rb)) / k);
    a.apply_impulse(-impulse);
    b.apply_impulse(impulse);
    assert!(sa.apply_impulse_at_offset(ra, -impulse));
    assert!(sb.apply_impulse_at_offset(rb, impulse));
    assert!((speed(&a, &sa, ra) - speed(&b, &sb, rb)).abs() < 1.0e-5);
    assert!(sa.angular_velocity().z > 0.0 && sb.angular_velocity().z < 0.0);
    let pa = a.mass * a.linear_velocity;
    let pb = b.mass * b.linear_velocity;
    close(pa + pb, Vec3::X * 10.0);
    close(
        a.position.cross(pa) + b.position.cross(pb) + sa.angular_momentum() + sb.angular_momentum(),
        Vec3::ZERO,
    );
}

#[test]
fn world_rotation_is_left_multiplied_and_normalized() {
    let start = Quat::from_rotation_x(0.6);
    let mut spin = AngularBody::new(start, Vec3::ONE);
    assert!(spin.set_angular_velocity(Vec3::Y * FRAC_PI_2));
    assert!(spin.integrate_orientation(1.0));
    let expected = Quat::from_rotation_y(FRAC_PI_2) * start;
    close(spin.rotation() * Vec3::Z, expected * Vec3::Z);
    assert!(spin.rotation().is_normalized());
}

#[test]
fn tumbling_cuboid_preserves_world_momentum_and_bounds_energy_drift() {
    let mut spin = AngularBody::new(
        Quat::from_rotation_y(0.2),
        box_inverse_inertia(1.0, Vec3::new(1.0, 2.0, 3.0)),
    );
    let start = Vec3::new(1.1, 2.0, -0.8);
    assert!(spin.set_angular_velocity(start));
    let l = spin.angular_momentum();
    let twice_energy = l.dot(start);
    for _ in 0..2400 {
        assert!(spin.integrate_orientation(1.0 / 240.0));
        assert_eq!(spin.angular_momentum(), l);
        assert!((spin.rotation().length_squared() - 1.0).abs() < 1.0e-6);
        assert!((l.dot(spin.angular_velocity()) / twice_energy - 1.0).abs() < 1.0e-3);
    }
    assert!((spin.angular_velocity() - start).length() > 0.01);
}

#[test]
fn rapidly_spinning_slender_rod_stays_stable_at_sixty_hz() {
    let mut spin = AngularBody::new(
        Quat::from_rotation_y(0.2),
        box_inverse_inertia(1.0, Vec3::new(0.1, 0.1, 2.0)),
    );
    let start = Vec3::new(4.4, 8.0, -3.2);
    assert!(spin.set_angular_velocity(start));
    let l = spin.angular_momentum();
    let twice_energy = l.dot(start);
    for _ in 0..600 {
        assert!(spin.integrate_orientation(1.0 / 60.0));
        let relative_drift = l.dot(spin.angular_velocity()) / twice_energy - 1.0;
        assert!(relative_drift.abs() < 1.0e-3, "{relative_drift}");
        assert_eq!(spin.angular_momentum(), l);
    }
    let before = spin;
    assert!(spin.commit_projection(spin.rotation(), 1.0 / 60.0));
    assert!(spin.commit_projection(-spin.rotation(), 1.0 / 60.0));
    assert_eq!(spin, before);
}

#[test]
fn joint_projection_applies_shortest_world_delta_only_once() {
    let start = Quat::from_rotation_x(0.5);
    let mut spin = AngularBody::new(start, Vec3::new(1.0, 2.0, 3.0));
    assert!(spin.set_angular_velocity(Vec3::X));
    let projected = Quat::from_rotation_z(0.05) * start;
    assert!(spin.commit_projection(-projected, 0.01));
    close(spin.angular_velocity(), Vec3::X + 5.0 * Vec3::Z);
    assert!(spin.commit_projection(projected, 0.01));
    close(spin.angular_velocity(), Vec3::X + 5.0 * Vec3::Z);
    close(spin.rotation() * Vec3::Y, projected * Vec3::Y);
}

#[test]
fn invalid_steps_and_nonfinite_inputs_do_not_poison_the_next_substep() {
    let mut spin = AngularBody::new(Quat::from_xyzw(f32::NAN, 0.0, 0.0, 0.0), Vec3::ONE);
    assert_eq!(spin.rotation(), Quat::IDENTITY);
    assert!(spin.apply_torque(Vec3::X));
    assert!(spin.apply_angular_impulse(Vec3::Y * 2.0));
    let saved = spin;
    for dt in [0.0, -0.1, f32::INFINITY, f32::NAN] {
        assert!(!spin.integrate_momentum(dt, 0.0));
        assert!(!spin.integrate_orientation(dt));
        assert!(!spin.commit_projection(Quat::IDENTITY, dt));
    }
    assert!(!spin.integrate_momentum(0.5, f32::NAN));
    assert!(!spin.integrate_orientation(f32::MAX));
    assert!(!spin.apply_torque(Vec3::NAN));
    assert!(!spin.set_angular_velocity(Vec3::NAN));
    assert!(!spin.apply_impulse_at_offset(Vec3::NAN, Vec3::ONE));
    assert!(!spin.commit_projection(Quat::from_xyzw(0.0, 0.0, 0.0, 0.0), 0.1));
    assert_eq!(spin, saved);
    assert!(spin.integrate_momentum(0.25, 0.0));
    close(spin.angular_momentum(), Vec3::new(0.25, 2.0, 0.0));
}

#[test]
fn gpu_lanes_use_xyzw_world_momentum_and_local_inverse_inertia() {
    let mut spin = AngularBody::new(Quat::from_rotation_y(0.6), Vec3::new(1.0, 2.0, 3.0));
    assert!(spin.apply_angular_impulse(Vec3::new(4.0, 5.0, 6.0)));
    let lanes = spin.gpu_lanes();
    assert_eq!(std::mem::size_of_val(&lanes), 48);
    assert_eq!(lanes[0], spin.rotation().to_array());
    assert_eq!(lanes[1], [4.0, 5.0, 6.0, 0.0]);
    assert_eq!(lanes[2], [1.0, 2.0, 3.0, 0.0]);
    assert!(ANGULAR_WGSL.contains("struct AngularBodyGpu"));
}
