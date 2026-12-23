use super::*;
use crate::character_controller::{CapsuleShape, CollisionWorld};
use cairn_scene::scene::BoxColliderComponent;

const DT: f32 = 1.0 / 60.0;

fn fixture(feet: Vec3) -> (Scene, u64) {
    let mut scene = Scene::default_demo();
    scene.entities.clear();
    let id = scene.add_empty("Player", None);
    scene.entities[0].position = feet + Vec3::Y * 1.7;
    (scene, id)
}

fn block(scene: &mut Scene, center: Vec3, size: Vec3) -> u64 {
    let id = scene.add_cube("Obstacle", center);
    scene.entities.last_mut().unwrap().box_collider = Some(BoxColliderComponent {
        size,
        ..Default::default()
    });
    id
}

fn walk(motor: &mut SceneCharacter, scene: &mut Scene, id: u64, speed: f32) -> MoveReport {
    motor
        .step(scene, id, Vec3::X * speed, false, DT)
        .unwrap()
        .movement
}

#[test]
fn first_tick_jump_held_button_landing_and_release() {
    let (mut scene, id) = fixture(Vec3::ZERO);
    let mut motor = SceneCharacter::default();
    let launch = motor.step(&mut scene, id, Vec3::X, true, DT).unwrap();
    assert!(launch.jumped && launch.vertical_speed > 0.0);
    assert_eq!(launch.movement.ground_state, GroundState::Airborne);
    assert!(!launch.movement.snapped_to_ground);
    let mut peak: f32 = 0.0;
    let mut landings = 0;
    for _ in 0..90 {
        let frame = motor.step(&mut scene, id, Vec3::ZERO, true, DT).unwrap();
        assert!(!frame.jumped);
        peak = peak.max(frame.movement.feet_position.y);
        landings += u32::from(frame.landed);
    }
    assert!((1.1..1.3).contains(&peak), "{peak}");
    assert_eq!(landings, 1);
    let grounded = walk(&mut motor, &mut scene, id, 0.0);
    assert_eq!(grounded.ground_state, GroundState::Grounded);
    assert!(grounded.feet_position.y.abs() <= 0.011);
    assert!(
        motor
            .step(&mut scene, id, Vec3::ZERO, true, DT)
            .unwrap()
            .jumped
    );
}

#[test]
fn airborne_press_has_no_impulse_and_ceiling_cancels_ascent() {
    let (mut scene, id) = fixture(Vec3::Y);
    let mut motor = SceneCharacter::default();
    let falling = motor
        .step(&mut scene, id, Vec3::Y * 90.0, true, DT)
        .unwrap();
    assert!(!falling.jumped && falling.vertical_speed < 0.0);
    scene.entities[0].position = Vec3::Y * 1.7;
    block(&mut scene, Vec3::Y * 2.1, Vec3::new(4.0, 0.2, 4.0));
    walk(&mut motor, &mut scene, id, 0.0);
    assert!(
        motor
            .step(&mut scene, id, Vec3::ZERO, true, DT)
            .unwrap()
            .jumped
    );
    let bump = motor.step(&mut scene, id, Vec3::ZERO, false, DT).unwrap();
    assert!(bump.movement.hit_ceiling);
    assert_eq!(bump.vertical_speed, 0.0);
    assert!(bump.movement.feet_position.y <= 0.201);
    assert!(
        !motor
            .step(&mut scene, id, Vec3::ZERO, true, DT)
            .unwrap()
            .jumped
    );
}

#[test]
fn slow_steps_climb_at_frame_scale_and_descend_without_a_jump() {
    let (mut scene, id) = fixture(Vec3::ZERO);
    for i in 0..3 {
        let height = 0.28 * (i + 1) as f32;
        block(
            &mut scene,
            Vec3::new(1.5 + i as f32, height * 0.5, 0.0),
            Vec3::new(1.0, height, 4.0),
        );
    }
    let mut motor = SceneCharacter::default();
    let mut stepped = false;
    for tick in 0..175 {
        let r = walk(&mut motor, &mut scene, id, 1.2);
        stepped |= r.stepped_up;
        assert_eq!(r.ground_state, GroundState::Grounded, "tick {tick}: {r:?}");
        assert!(r.applied_motion.x <= 0.0201);
    }
    let feet = motor.controller.feet_position();
    assert!(
        stepped && feet.x > 3.4 && (feet.y - 0.84).abs() < 0.012,
        "{feet:?}"
    );
    for _ in 0..175 {
        walk(&mut motor, &mut scene, id, -1.2);
    }
    assert!(motor.controller.feet_position().y.abs() < 0.015);
}

#[test]
fn tall_riser_low_headroom_and_disabled_steps_block_walking() {
    for (height, ceiling, enabled) in [
        (0.46, false, true),
        (0.26, true, true),
        (0.08, false, false),
    ] {
        let (mut scene, id) = fixture(Vec3::ZERO);
        block(
            &mut scene,
            Vec3::new(2.0, height * 0.5, 0.0),
            Vec3::new(2.0, height, 4.0),
        );
        if ceiling {
            block(&mut scene, Vec3::Y * 2.0, Vec3::new(6.0, 0.2, 6.0));
        }
        let mut settings = CharacterSettings::default();
        if !enabled {
            settings.capsule.step_height = 0.0;
        }
        let mut motor = SceneCharacter::new(settings).unwrap();
        let mut hit_wall = false;
        for _ in 0..80 {
            hit_wall |= walk(&mut motor, &mut scene, id, 2.0).hit_wall;
        }
        let feet = motor.controller.feet_position();
        assert!(
            hit_wall && feet.x < 0.81 && feet.y < 0.015,
            "height {height}, feet {feet:?}"
        );
    }
}

#[test]
fn rotated_ramp_is_walkable_both_ways_and_snaps_down() {
    let angle = 30.0_f32.to_radians();
    let slope = |x: f32| 2.0 + x * angle.tan() + (0.2 + 0.32) / angle.cos() - 0.32;
    let (mut scene, id) = fixture(Vec3::new(-1.5, slope(-1.5), 0.0));
    block(&mut scene, Vec3::Y * 2.0, Vec3::new(20.0, 0.4, 5.0));
    scene.entities[1].rotation_deg.z = 30.0;
    let mut motor = SceneCharacter::default();
    for _ in 0..60 {
        let r = walk(&mut motor, &mut scene, id, 3.0);
        assert_eq!(r.ground_state, GroundState::Grounded, "{r:?}");
        assert!((r.ground_angle_rad.unwrap() - angle).abs() < 0.001);
        assert!(!r.hit_wall && !r.stepped_up);
    }
    assert!(motor.controller.position.x > 0.5);
    let mut snapped = false;
    for _ in 0..40 {
        let r = walk(&mut motor, &mut scene, id, -3.0);
        snapped |= r.snapped_to_ground;
        assert_eq!(r.ground_state, GroundState::Grounded);
        assert!((r.feet_position.y - slope(r.feet_position.x)).abs() < 0.02);
    }
    assert!(snapped);
}

#[test]
fn steep_ramp_blocks_uphill_walk_and_is_not_jump_support() {
    let (mut scene, id) = fixture(-Vec3::X);
    block(&mut scene, Vec3::ZERO, Vec3::new(20.0, 0.4, 6.0));
    scene.entities[1].rotation_deg.z = 60.0;
    let mut motor = SceneCharacter::default();
    let mut blocked = false;
    for _ in 0..60 {
        let r = walk(&mut motor, &mut scene, id, 2.5);
        blocked |= r.hit_wall;
        assert!(r.feet_position.y < 0.02, "{r:?}");
    }
    assert!(blocked && motor.controller.position.x < 0.0);
    scene.entities[0].position = Vec3::new(0.0, 1.7 + 0.72, 0.0);
    let steep = motor.step(&mut scene, id, Vec3::X * 3.0, true, DT).unwrap();
    assert!(!steep.jumped);
    assert_eq!(
        steep.movement.ground_state,
        GroundState::SteepSlope,
        "{steep:?}"
    );
    assert!(steep.movement.applied_motion.y <= 0.001);
}

#[test]
fn removing_support_releases_ground_and_groundless_world_allows_falling() {
    let (mut scene, id) = fixture(Vec3::Y);
    block(&mut scene, Vec3::Y * 0.5, Vec3::new(5.0, 1.0, 5.0));
    let mut motor = SceneCharacter::new(CharacterSettings {
        ground_y: None,
        ..Default::default()
    })
    .unwrap();
    assert_eq!(
        walk(&mut motor, &mut scene, id, 0.0).ground_state,
        GroundState::Grounded
    );
    scene.entities[1].position.x = 20.0;
    let r = motor.step(&mut scene, id, Vec3::ZERO, true, DT).unwrap();
    assert!(!r.jumped && r.vertical_speed < 0.0);
    for _ in 0..60 {
        walk(&mut motor, &mut scene, id, 0.0);
    }
    assert!(motor.controller.feet_position().y < -5.0);
}

#[test]
fn capsule_misses_square_corner_and_hits_round_boundary() {
    let (mut scene, id) = fixture(Vec3::ZERO);
    block(&mut scene, Vec3::ZERO, Vec3::splat(2.0));
    let mut world = SceneCollisionWorld::new(None);
    world.refresh(&scene, Some(id));
    let cap = CapsuleShape::new(Vec3::new(-2.0, 0.0, 1.24), 0.32, 0.58, Vec3::Y);
    assert!(world.cast_capsule(&cap, Vec3::X, 0.75).is_none());
    let hit = world.cast_capsule(&cap, Vec3::X, 2.0).unwrap();
    let expected = 1.0 - (0.32_f32.powi(2) - 0.24_f32.powi(2)).sqrt();
    assert!((hit.distance - expected).abs() < 0.0001, "{hit:?}");
    assert!((hit.point.x + 1.0).abs() < 0.001 && (hit.point.z - 1.0).abs() < 0.001);
    assert!((hit.normal.z - 0.75).abs() < 0.001);
}

#[test]
fn fast_motion_slides_along_thin_wall_and_depenetrates_spawn() {
    let (mut scene, id) = fixture(Vec3::ZERO);
    block(&mut scene, Vec3::X, Vec3::new(0.01, 10.0, 10.0));
    let mut motor = SceneCharacter::default();
    let r = motor
        .step(&mut scene, id, Vec3::new(500.0, 0.0, 6.0), false, DT)
        .unwrap()
        .movement;
    assert!(
        r.hit_wall && r.position.x < 0.68 && (r.position.z - 0.1).abs() < 0.001,
        "{r:?}"
    );
    scene.entities[0].position = Vec3::new(0.95, 1.6, 0.0);
    let r = walk(&mut motor, &mut scene, id, 0.0);
    assert!(
        r.feet_position.y >= -0.0001 && r.position.x <= 0.676,
        "{r:?}"
    );
    assert!(
        motor
            .world
            .compute_penetration(&motor.controller.capsule())
            .is_none()
    );
}

#[test]
fn scene_filtering_parented_player_and_rendered_cube_fallback() {
    let (mut scene, id) = fixture(Vec3::ZERO);
    let root = scene.add_empty("Rig", None);
    scene.entities[1].scale = Vec3::new(2.0, 1.0, 3.0);
    scene.entities[1].rotation_deg.y = 90.0;
    scene.entities[0].parent_id = Some(root);
    scene.entities[0].box_collider = Some(BoxColliderComponent::default());
    let child = scene.add_cube("Accessory", Vec3::ZERO);
    assert!(scene.set_parent(child, Some(id)));
    block(&mut scene, Vec3::X, Vec3::splat(2.0));
    scene
        .entities
        .last_mut()
        .unwrap()
        .box_collider
        .as_mut()
        .unwrap()
        .is_trigger = true;
    scene.add_cube("Gameplay trigger", Vec3::X);
    scene.entities.last_mut().unwrap().trigger = Some(Default::default());
    let hidden = scene.add_empty("Invisible", None);
    scene.entities.last_mut().unwrap().visible = false;
    let hidden_child = scene.add_cube("Hidden wall", Vec3::X);
    assert!(scene.set_parent(hidden_child, Some(hidden)));
    scene.add_cube("Visible cube", Vec3::new(3.0, 0.5, 0.0));
    let mut motor = SceneCharacter::default();
    for _ in 0..60 {
        walk(&mut motor, &mut scene, id, 5.0);
    }
    let eye = scene.world_position(id);
    assert!(
        (eye.x - 2.175).abs() < 0.01 && eye.z.abs() < 0.001,
        "{eye:?}"
    );
    assert!((eye.y - 1.7).abs() < 0.01);
}

#[test]
fn affine_collider_keeps_local_offset_and_world_face_normal() {
    let (mut scene, id) = fixture(Vec3::ZERO);
    let parent = scene.add_empty("Affine", None);
    scene.entities[1].scale = Vec3::new(-2.0, 1.0, 3.0);
    scene.entities[1].rotation_deg.y = 25.0;
    let child = block(&mut scene, Vec3::Y, Vec3::new(5.0, 0.4, 4.0));
    scene.entities[2].rotation_deg.z = 30.0;
    scene.entities[2].box_collider.as_mut().unwrap().center = Vec3::X;
    assert!(scene.set_parent(child, Some(parent)));
    let m = scene.world_matrix(child);
    let top = m.transform_point3(Vec3::new(1.0, 0.2, 0.0));
    let normal = m
        .inverse()
        .transpose()
        .transform_vector3(Vec3::Y)
        .normalize();
    let cap = CapsuleShape::new(top + normal * 1.9, 0.32, 0.58, normal);
    let mut world = SceneCollisionWorld::new(None);
    world.refresh(&scene, Some(id));
    let hit = world.cast_capsule(&cap, -normal, 2.0).unwrap();
    assert!((hit.distance - 1.0).abs() < 0.001, "{hit:?}");
    assert!(hit.normal.abs_diff_eq(normal, 0.001) && hit.point.abs_diff_eq(top, 0.001));
}

#[test]
fn long_play_tick_and_fixed_ticks_travel_the_same_distance() {
    let (mut scene, id) = fixture(Vec3::ZERO);
    let mut other = scene.clone();
    let mut motor = SceneCharacter::default();
    let mut reference = SceneCharacter::default();
    let long = motor
        .step(&mut scene, id, Vec3::X * 5.0, false, 1.0)
        .unwrap();
    for _ in 0..60 {
        walk(&mut reference, &mut other, id, 5.0);
    }
    assert!(
        long.movement
            .applied_motion
            .abs_diff_eq(Vec3::X * 5.0, 0.0001)
    );
    assert!(
        scene
            .world_position(id)
            .abs_diff_eq(other.world_position(id), 0.0001)
    );
}

#[test]
fn default_demo_camera_moves_and_stops_at_the_cairn() {
    let mut scene = Scene::default_demo();
    let id = scene
        .entities
        .iter()
        .find(|e| e.camera_component.as_ref().is_some_and(|c| c.is_main))
        .unwrap()
        .id;
    let mut motor = SceneCharacter::default();
    let mut blocked = false;
    for _ in 0..75 {
        let r = motor
            .step(&mut scene, id, -Vec3::Z * 5.0, false, DT)
            .unwrap()
            .movement;
        blocked |= r.hit_wall;
        assert_eq!(r.ground_state, GroundState::Grounded);
    }
    let eye = scene.world_position(id);
    assert!(
        blocked && eye.z > 1.1 && eye.z < 1.7 && (eye.y - 1.7).abs() < 0.01,
        "{eye:?}"
    );
}

#[test]
fn small_drop_keeps_support_but_a_cliff_releases_it() {
    for height in [0.15, 1.5] {
        let (mut scene, id) = fixture(Vec3::Y * height);
        block(
            &mut scene,
            Vec3::new(0.0, height * 0.5, 0.0),
            Vec3::new(2.0, height, 4.0),
        );
        let mut motor = SceneCharacter::default();
        let mut airborne = false;
        let mut snapped = false;
        for _ in 0..30 {
            let r = walk(&mut motor, &mut scene, id, 4.0);
            snapped |= r.snapped_to_ground;
            airborne |= r.ground_state == GroundState::Airborne;
        }
        if height < 0.2 {
            assert!(snapped && !airborne && motor.controller.feet_position().y.abs() < 0.012);
        } else {
            assert!(airborne && motor.vertical_speed < 0.0);
        }
    }
}

#[test]
fn moving_parent_preserves_jump_but_a_local_teleport_resets_it() {
    let (mut scene, id) = fixture(Vec3::ZERO);
    let parent = scene.add_empty("Moving rig", None);
    assert!(scene.set_parent(id, Some(parent)));
    let mut motor = SceneCharacter::default();
    let first = motor.step(&mut scene, id, Vec3::ZERO, true, DT).unwrap();
    scene.entities[1].position.x = 2.0;
    let next = motor.step(&mut scene, id, Vec3::ZERO, true, DT).unwrap();
    assert!(!next.jumped && next.vertical_speed > 0.0);
    assert!(next.movement.feet_position.y > first.movement.feet_position.y);
    assert!((scene.world_position(id).x - 2.0).abs() < 0.0001);
    scene.entities[0].position = Vec3::Y * 1.7;
    let reset = motor.step(&mut scene, id, Vec3::ZERO, false, DT).unwrap();
    assert_eq!(reset.movement.ground_state, GroundState::Grounded);
    assert_eq!(reset.vertical_speed, 0.0);
}

#[test]
fn bad_inputs_and_singular_parents_do_not_write_the_scene() {
    let (mut scene, id) = fixture(Vec3::ZERO);
    let start = scene.entities[0].position;
    let mut motor = SceneCharacter::default();
    for dt in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        assert_eq!(
            motor.step(&mut scene, id, Vec3::X, true, dt),
            Err(CharacterError::InvalidInput)
        );
    }
    assert_eq!(
        motor.step(&mut scene, id, Vec3::NAN, false, DT),
        Err(CharacterError::InvalidInput)
    );
    let root = scene.add_empty("Root", None);
    scene.entities[1].scale.x = 0.0;
    scene.entities[0].parent_id = Some(root);
    assert_eq!(
        motor.step(&mut scene, id, Vec3::X, true, DT),
        Err(CharacterError::InvalidTransform)
    );
    assert_eq!(scene.entities[0].position, start);
    assert!(motor.entity.is_none());
}
