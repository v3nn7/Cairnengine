use super::*;
use cairn_scene::{FlyCamera, MeshKind};
use glam::{Mat3, Vec2};

fn scene() -> Scene {
    let mut scene = Scene::default();
    scene.entities = vec![Entity::new(1, "child", Vec3::ZERO, MeshKind::Cube)];
    scene
}

fn parent(scene: &mut Scene, scale: Vec3, degrees: Vec3) {
    scene.entities[0].parent_id = Some(2);
    let mut parent = Entity::new(2, "parent", Vec3::new(2.0, -3.0, 1.0), MeshKind::Cube);
    parent.rotation_deg = degrees;
    parent.scale = scale;
    scene.entities.push(parent);
}

fn ray(x: f32, y: f32) -> (Vec3, Vec3) {
    (Vec3::new(x, y, 10.0), -Vec3::Z)
}

fn ring_ray(g: Gizmo, axis: usize, degrees: f32) -> (Vec3, Vec3) {
    let Geometry::Ring { u, v } = g.geometry(axis).unwrap() else {
        panic!()
    };
    let (s, c) = degrees.to_radians().sin_cos();
    let n = u.cross(v).normalize();
    (g.pivot() + u * c + v * s + n * 4.0, -n)
}

fn close(v: Vec3, expected: Vec3) {
    assert!(v.abs_diff_eq(expected, 2e-5), "{v:?} vs {expected:?}");
}

fn rotation_close(scene: &Scene, expected: DQuat) {
    let q = Pose::read(&scene.entities[0]).rotation();
    assert!(q.dot(expected).abs() > 1.0 - 1e-10, "{q:?} vs {expected:?}");
}

#[test]
fn camera_rays_hold_the_grab_offset_in_both_projection_modes() {
    for is_2d in [false, true] {
        let mut scene = scene();
        let camera = FlyCamera {
            is_2d,
            ..Default::default()
        };
        let aspect = 16.0 / 9.0;
        let at = |pos| {
            let ndc = camera.view_projection_matrix(aspect).project_point3(pos);
            camera.screen_ray(Vec2::new(0.5 + ndc.x * 0.5, 0.5 - ndc.y * 0.5), aspect)
        };
        let frame = Gizmo::new(&scene, 1, Mode::MoveWorld, 2.0).unwrap();
        let mut drag = frame.begin(0, at(0.6 * Vec3::X)).unwrap();
        drag.update(&mut scene, at(1.4 * Vec3::X), Snap::OFF)
            .unwrap();
        assert!(scene.entities[0].position.abs_diff_eq(0.8 * Vec3::X, 2e-4));
        drag.cancel(&mut scene).unwrap();
    }
}

#[test]
fn absolute_grid_ties_and_return_to_an_off_grid_start() {
    let mut scene = scene();
    let start = Vec3::new(-1.125, 0.38, 0.9);
    scene.entities[0].position = start;
    let mut drag = Gizmo::new(&scene, 1, Mode::MoveWorld, 2.0)
        .unwrap()
        .begin(0, ray(0.0, 0.0))
        .unwrap();
    assert!(
        !drag
            .update(&mut scene, ray(0.0, 0.0), Snap::default())
            .unwrap()
    );
    for (x, expected) in [(-0.25, -1.5), (1.25, 0.25), (0.0, -1.125)] {
        drag.update(&mut scene, ray(x, 5.0), Snap::default())
            .unwrap();
        assert_eq!(
            scene.entities[0].position,
            Vec3::new(expected, start.y, start.z)
        );
    }
    assert!(drag.finish(&mut scene).unwrap().is_none());
}

#[test]
fn world_and_local_movement_follow_the_constrained_axis_through_parent_scale() {
    let mut scene = scene();
    scene.entities[0].position = Vec3::new(0.25, -0.5, 1.0);
    scene.entities[0].rotation_deg = Vec3::new(12.0, -25.0, 80.0);
    parent(
        &mut scene,
        Vec3::new(2.0, 3.0, 4.0),
        Vec3::new(15.0, 90.0, 0.0),
    );
    let pivot = scene.world_position(1);
    let mut drag = Gizmo::new(&scene, 1, Mode::MoveWorld, 2.0)
        .unwrap()
        .begin(0, ray(0.0, 0.0))
        .unwrap();
    drag.update(&mut scene, ray(1.0, 0.0), Snap::OFF).unwrap();
    close(scene.world_position(1), pivot + Vec3::X);
    drag.cancel(&mut scene).unwrap();

    let frame = Gizmo::new(&scene, 1, Mode::MoveLocal, 1.0).unwrap();
    let Geometry::Axis { direction, .. } = frame.geometry(1).unwrap() else {
        panic!()
    };
    close(
        direction,
        scene.world_matrix(1).transform_vector3(Vec3::Y).normalize(),
    );
    let normal = direction.cross(Vec3::Z).normalize();
    let at = |d: f32| (pivot + normal * 3.0 + direction * d, -normal);
    let mut drag = frame.begin(1, at(0.0)).unwrap();
    drag.update(&mut scene, at(0.38), Snap::default()).unwrap();
    close(scene.world_position(1), pivot + direction * 0.5);
    drag.cancel(&mut scene).unwrap();
}

#[test]
fn scaling_snaps_the_multiplier_and_preserves_reflections_and_other_axes() {
    let mut scene = scene();
    let scale = Vec3::new(-2.0, -0.002, 0.03);
    scene.entities[0].scale = scale;
    let mut drag = Gizmo::new(&scene, 1, Mode::ScaleLocal, 2.0)
        .unwrap()
        .begin(0, ray(2.0, 0.0))
        .unwrap();
    drag.update(&mut scene, ray(2.72, 0.0), Snap::default())
        .unwrap();
    close(scene.entities[0].scale, Vec3::new(-2.8, scale.y, scale.z));
    drag.update(&mut scene, ray(-10.0, 0.0), Snap::OFF).unwrap();
    assert_eq!(scene.entities[0].scale, Vec3::new(-0.05, scale.y, scale.z));
    drag.cancel(&mut scene).unwrap();
    assert_eq!(scene.entities[0].scale, scale);
}

#[test]
fn oblique_local_ring_measures_the_angle_in_its_own_basis() {
    let mut scene = scene();
    scene.entities[0].rotation_deg = Vec3::new(28.0, -17.0, 44.0);
    let start = Pose::read(&scene.entities[0]);
    parent(
        &mut scene,
        Vec3::new(4.0, -1.0, 2.0),
        Vec3::new(15.0, 20.0, 32.0),
    );
    let g = Gizmo::new(&scene, 1, Mode::RotateLocal, 1.7).unwrap();
    let mut drag = g.begin(1, ring_ray(g, 1, 170.0)).unwrap();
    for (sample, degrees) in [
        (-170.0, 15.0_f64),
        (-161.0, 30.0),
        (170.0, 0.0),
        (141.0, -30.0),
    ] {
        drag.update(&mut scene, ring_ray(g, 1, sample), Snap::default())
            .unwrap();
        rotation_close(
            &scene,
            start.rotation() * DQuat::from_rotation_y(degrees.to_radians()),
        );
    }
    drag.update(&mut scene, ring_ray(g, 1, 141.0), Snap::OFF)
        .unwrap();
    assert!((drag.amount().to_degrees() + 29.0).abs() < 1e-4);
    drag.cancel(&mut scene).unwrap();
    assert_eq!(Pose::read(&scene.entities[0]), start);
}

#[test]
fn repeated_turns_keep_unsnapped_residual_and_do_not_create_a_noop_edit() {
    let mut scene = scene();
    scene.entities[0].rotation_deg.z = 370.0;
    let g = Gizmo::new(&scene, 1, Mode::RotateLocal, 1.0).unwrap();
    let mut drag = g.begin(2, ring_ray(g, 2, 0.0)).unwrap();
    for i in 1..=720 {
        drag.update(
            &mut scene,
            ring_ray(g, 2, (i % 360) as f32),
            Snap::default(),
        )
        .unwrap();
        if i == 62 {
            assert_eq!(scene.entities[0].rotation_deg.z, 430.0);
        }
    }
    assert!((drag.amount().to_degrees() - 720.0).abs() < 1e-8);
    assert!(drag.finish(&mut scene).unwrap().is_none());
    assert_eq!(scene.entities[0].rotation_deg.z, 370.0);
}

#[test]
fn world_rotation_respects_handedness_and_rejects_unrepresentable_shear() {
    let mut scene = scene();
    scene.entities[0].rotation_deg = Vec3::new(22.0, 12.0, 14.0);
    parent(
        &mut scene,
        Vec3::new(-2.0, 3.0, 2.0),
        Vec3::new(0.0, 28.0, 0.0),
    );
    let g = Gizmo::new(&scene, 1, Mode::RotateWorld, 1.0).unwrap();
    assert!(g.geometry(0).is_none());
    assert!(g.geometry(2).is_none());
    let before = Mat3::from_mat4(scene.world_matrix(1));
    let mut drag = g.begin(1, ring_ray(g, 1, 0.0)).unwrap();
    drag.update(&mut scene, ring_ray(g, 1, 46.0), Snap::default())
        .unwrap();
    let expected = Mat3::from_rotation_y(45.0_f32.to_radians()) * before;
    assert!(Mat3::from_mat4(scene.world_matrix(1)).abs_diff_eq(expected, 2e-5));
    drag.cancel(&mut scene).unwrap();
}

#[test]
fn world_yaw_at_both_pitch_singularities_is_continuous() {
    for pitch in [-90.0, 90.0] {
        let mut scene = scene();
        let start = Vec3::new(pitch, 173.0, 33.0);
        scene.entities[0].rotation_deg = start;
        let q = Pose::read(&scene.entities[0]).rotation();
        let g = Gizmo::new(&scene, 1, Mode::RotateWorld, 1.0).unwrap();
        let mut drag = g.begin(1, ring_ray(g, 1, 0.0)).unwrap();
        drag.update(&mut scene, ring_ray(g, 1, 30.0), Snap::default())
            .unwrap();
        rotation_close(&scene, DQuat::from_rotation_y(30.0_f64.to_radians()) * q);
        assert!(scene.entities[0].rotation_deg.distance(start) < 25.0);
        drag.cancel(&mut scene).unwrap();
    }
}

#[test]
fn edge_on_tangent_has_the_correct_sign_and_scales_with_the_radius() {
    for length in [0.25, 2.0] {
        let mut scene = scene();
        let g = Gizmo::new(&scene, 1, Mode::RotateWorld, length).unwrap();
        let mut drag = g.begin(1, ray(0.0, 0.0)).unwrap();
        drag.update(&mut scene, ray(0.92 * length, 0.0), Snap::OFF)
            .unwrap();
        assert!((drag.amount() - 1.0).abs() < 1e-6);
        rotation_close(&scene, DQuat::from_rotation_y(1.0));
        drag.cancel(&mut scene).unwrap();
    }
}

#[test]
fn invalid_frames_rays_and_steps_cannot_corrupt_the_preview() {
    let mut scene = scene();
    let g = Gizmo::new(&scene, 1, Mode::MoveWorld, 1.0).unwrap();
    assert!(g.begin(3, ray(0.0, 0.0)).is_none());
    assert!(g.begin(2, ray(0.0, 0.0)).is_none());
    assert!(g.begin(0, (Vec3::Z, Vec3::Z)).is_none());
    assert!(g.begin(0, (Vec3::ZERO, Vec3::ZERO)).is_none());
    let mut drag = g.begin(0, ray(0.0, 0.0)).unwrap();
    let bad_snap = Snap {
        move_snap: f32::NAN,
        ..Snap::OFF
    };
    drag.update(&mut scene, ray(0.3, 0.0), bad_snap).unwrap();
    for invalid in [
        (Vec3::Z, Vec3::X),
        (Vec3::Z, Vec3::NAN),
        ray(f32::INFINITY, 0.0),
    ] {
        assert!(!drag.update(&mut scene, invalid, Snap::default()).unwrap());
        assert_eq!(scene.entities[0].position, Vec3::new(0.3, 0.0, 0.0));
    }
    drag.cancel(&mut scene).unwrap();

    let ring = Gizmo::new(&scene, 1, Mode::RotateLocal, 1.0).unwrap();
    assert!(ring.begin(2, ray(0.0, 0.0)).is_none());
    parent(&mut scene, Vec3::new(1.0, 0.0, 1.0), Vec3::ZERO);
    assert!(Gizmo::new(&scene, 1, Mode::MoveWorld, 1.0).is_none());
    scene.entities[1].scale = Vec3::ONE;
    scene.entities[1].visible = false;
    assert!(Gizmo::new(&scene, 1, Mode::MoveWorld, 1.0).is_none());
}

#[test]
fn one_drag_yields_one_before_snapshot_and_an_exact_reversible_edit() {
    let mut scene = scene();
    let start = Pose::read(&scene.entities[0]);
    let g = Gizmo::new(&scene, 1, Mode::MoveWorld, 1.0).unwrap();
    let mut drag = g.begin(1, ray(0.0, 0.0)).unwrap();
    assert_eq!((drag.entity_id(), drag.axis()), (1, 1));
    for i in 1..=99 {
        drag.update(&mut scene, ray(0.0, i as f32 / 100.0), Snap::default())
            .unwrap();
    }
    scene.entities[0].name = "independent rename".into();
    let end = Pose::read(&scene.entities[0]);
    assert_eq!(end.position, Vec3::Y);
    let edit = drag.finish(&mut scene).unwrap().unwrap();
    let undo_snapshot = scene.clone();
    assert_eq!(Pose::read(&undo_snapshot.entities[0]), start);
    edit.apply(&mut scene).unwrap();
    assert_eq!(Pose::read(&scene.entities[0]), end);
    edit.revert(&mut scene).unwrap();
    assert_eq!(Pose::read(&scene.entities[0]), start);
    edit.apply(&mut scene).unwrap();
    assert_eq!(Pose::read(&scene.entities[0]), end);
    assert_eq!(scene.entities[0].name, "independent rename");
}

#[test]
fn stale_target_and_ancestor_changes_are_not_overwritten() {
    let mut scene = scene();
    parent(&mut scene, Vec3::ONE, Vec3::ZERO);
    let g = Gizmo::new(&scene, 1, Mode::MoveWorld, 1.0).unwrap();
    let mut drag = g.begin(0, ray(0.0, 0.0)).unwrap();
    drag.update(&mut scene, ray(0.5, 0.0), Snap::OFF).unwrap();
    scene.entities[1].position.x += 1.0;
    assert!(drag.finish(&mut scene).is_err());
    assert_eq!(scene.entities[0].position, Vec3::ZERO);
    assert_eq!(scene.entities[1].position.x, 3.0);

    let frame = Gizmo::new(&scene, 1, Mode::MoveWorld, 1.0).unwrap();
    let mut drag = frame.begin(0, ray(0.0, 0.0)).unwrap();
    scene.entities[0].position.x = 42.0;
    assert_eq!(
        drag.update(&mut scene, ray(1.0, 0.0), Snap::OFF),
        Err(Conflict)
    );
    assert_eq!(drag.cancel(&mut scene), Err(Conflict));
    assert_eq!(scene.entities[0].position.x, 42.0);
    let drag = frame.begin(0, ray(0.0, 0.0)).unwrap();
    scene.entities.remove(0);
    assert!(drag.finish(&mut scene).is_err());
    assert_eq!(scene.entities[0].id, 2);
}

#[test]
fn guide_instances_stay_finite_and_bounded_at_extreme_snap_density() {
    let mut scene = scene();
    let g = Gizmo::new(&scene, 1, Mode::RotateLocal, 1.0).unwrap();
    let mut drag = g.begin(2, ray(1.0, 0.0)).unwrap();
    let snap = Snap {
        rotate_snap_deg: 0.00001,
        ..Snap::OFF
    };
    for (x, y) in [(0.0, 1.0), (-1.0, 0.0), (0.0, -1.0), (1.0, 0.0), (0.0, 1.0)] {
        drag.update(&mut scene, ray(x, y), snap).unwrap();
    }
    let mut lines = Vec::new();
    drag.guide(|line| lines.push(line));
    assert!((100..=146).contains(&lines.len()));
    for line in &lines {
        let data = line.instance();
        assert!(data.into_iter().all(f32::is_finite));
        assert_eq!(data[3], line.width_px);
        assert_eq!(data[7], line.opacity);
    }
    close(lines.last().unwrap().end, Vec3::Y * 0.92);
    drag.cancel(&mut scene).unwrap();
}

#[test]
fn crossing_the_undefined_ring_center_reanchors_without_a_half_turn() {
    let mut scene = scene();
    let g = Gizmo::new(&scene, 1, Mode::RotateLocal, 1.0).unwrap();
    let mut drag = g.begin(2, ray(1.0, 0.0)).unwrap();
    drag.update(&mut scene, ray(0.0, 1.0), Snap::OFF).unwrap();
    assert!(!drag.update(&mut scene, ray(0.0, 0.0), Snap::OFF).unwrap());
    drag.update(&mut scene, ray(0.0, -1.0), Snap::OFF).unwrap();
    assert!((drag.amount().to_degrees() - 90.0).abs() < 1e-6);
    drag.update(&mut scene, ray(1.0, 0.0), Snap::OFF).unwrap();
    assert!((drag.amount().to_degrees() - 180.0).abs() < 1e-6);
    drag.cancel(&mut scene).unwrap();
}

#[test]
fn rotated_basis_keeps_the_same_ellipse_size_through_anisotropic_scale() {
    let mut scene = scene();
    parent(&mut scene, Vec3::new(4.0, 1.0, 2.0), Vec3::ZERO);
    for angle in [0.0, 15.0, 45.0, 60.0, 90.0] {
        scene.entities[0].rotation_deg.z = angle;
        let g = Gizmo::new(&scene, 1, Mode::RotateLocal, 1.0).unwrap();
        let Geometry::Ring { u, v } = g.geometry(2).unwrap() else {
            panic!()
        };
        let (s, c) = angle.to_radians().sin_cos();
        close(u * c - v * s, Vec3::X * 0.92);
        close(u * s + v * c, Vec3::Y * 0.23);
    }
}
