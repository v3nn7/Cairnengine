//! Exercises the public PhysicsWorld::step(Scene, dt) used by editor Play and Step.
use cairn_dynamics::PhysicsWorld;
use cairn_scene::scene::{BoxColliderComponent, Entity, RigidbodyComponent, Scene};
use glam::Vec3;

fn blank() -> Scene {
    let mut scene = Scene::default_demo();
    scene.entities.clear();
    scene
}

fn entity(scene: &mut Scene, id: u64) -> &mut Entity {
    scene.entities.iter_mut().find(|e| e.id == id).unwrap()
}

fn solid(scene: &mut Scene, name: &str, position: Vec3, size: Vec3) -> u64 {
    let id = scene.add_cube(name, position);
    entity(scene, id).box_collider = Some(BoxColliderComponent {
        size,
        ..Default::default()
    });
    id
}

fn mover(scene: &mut Scene, pos: Vec3) -> u64 {
    let id = solid(scene, "Crate", pos, Vec3::ONE);
    entity(scene, id).rigidbody = Some(RigidbodyComponent {
        drag: 0.0,
        ..Default::default()
    });
    id
}

fn near(a: f32, b: f32) {
    assert!((a - b).abs() < 0.002, "expected {b}, got {a}");
}

#[test]
fn editor_demo_crate_rests_on_the_cairn_not_the_infinite_floor() {
    let mut scene = Scene::default_demo();
    let id = mover(&mut scene, Vec3::Y * 5.0);
    let mut world = PhysicsWorld::new();
    for _ in 0..180 {
        world.step(&mut scene, 1.0 / 60.0);
    }
    near(scene.world_position(id).y, 1.4); // base top .9 plus box half-height .5
    near(world.velocity(id).y, 0.0);
}

#[test]
fn thin_wall_catches_a_fast_box_and_leaves_tangential_travel() {
    let mut scene = blank();
    solid(
        &mut scene,
        "Wall",
        Vec3::new(4.0, 4.0, 0.0),
        Vec3::new(0.02, 8.0, 20.0),
    );
    let id = mover(&mut scene, Vec3::Y * 3.0);
    let mut world = PhysicsWorld::new();
    world.gravity = Vec3::ZERO;
    world.set_velocity(id, Vec3::new(100.0, 0.0, 20.0));
    world.step(&mut scene, 0.1);
    let p = scene.world_position(id);
    near(p.x, 3.49);
    near(p.z, 2.0);
    near(world.velocity(id).x, 0.0);
    near(world.velocity(id).z, 20.0);
}

#[test]
fn rotated_beam_does_not_block_empty_corners_of_broadphase_bounds() {
    let mut scene = blank();
    let beam = solid(
        &mut scene,
        "Narrow diagonal beam",
        Vec3::Y * 3.0,
        Vec3::new(8.0, 0.2, 0.3),
    );
    entity(&mut scene, beam).rotation_deg.y = 45.0;
    let on = mover(&mut scene, Vec3::new(0.0, 8.0, 0.0));
    let miss = mover(&mut scene, Vec3::new(2.0, 8.0, 2.0));
    let mut world = PhysicsWorld::new();
    world.set_velocity(on, -Vec3::Y * 100.0);
    world.set_velocity(miss, -Vec3::Y * 100.0);
    world.step(&mut scene, 0.1);
    near(scene.world_position(on).y, 3.6);
    near(scene.world_position(miss).y, 0.5);
}

#[test]
fn tilted_ramp_removes_inward_speed_not_downhill_motion() {
    let mut scene = blank();
    let ramp = solid(&mut scene, "Ramp", Vec3::Y * 3.0, Vec3::new(20.0, 0.2, 8.0));
    entity(&mut scene, ramp).rotation_deg.z = 25.0;
    let normal = scene
        .world_matrix(ramp)
        .transform_vector3(Vec3::Y)
        .normalize();
    let id = mover(&mut scene, Vec3::new(0.0, 7.0, 0.0));
    let mut world = PhysicsWorld::new();
    world.gravity = Vec3::ZERO;
    world.set_velocity(id, -Vec3::Y * 48.0);
    world.step(&mut scene, 0.1);
    assert!(scene.world_position(id).y > 2.5);
    assert!(world.velocity(id).x < -2.0);
    near(world.velocity(id).dot(normal), 0.0);
}

#[test]
fn mirrored_hierarchy_offsets_and_live_collider_changes_match_scene_graph() {
    let mut scene = blank();
    let p = scene.add_empty("Platform group", None);
    let parent = entity(&mut scene, p);
    parent.position = Vec3::new(4.0, 3.0, -2.0);
    parent.rotation_deg.y = 90.0;
    parent.scale = Vec3::new(-2.0, 1.5, 0.5);
    let platform = solid(
        &mut scene,
        "Offset kinematic",
        Vec3::new(1.0, 1.0, 0.0),
        Vec3::new(2.0, 0.2, 3.0),
    );
    entity(&mut scene, platform).rigidbody = Some(RigidbodyComponent {
        is_kinematic: true,
        ..Default::default()
    });
    assert!(scene.set_parent(platform, Some(p)));
    let collider = entity(&mut scene, platform).box_collider.as_mut().unwrap();
    collider.center = Vec3::new(-0.2, 0.5, 0.0);
    let top = scene
        .world_matrix(platform)
        .transform_point3(Vec3::new(-0.2, 0.6, 0.0));
    let id = mover(&mut scene, top + Vec3::Y * 3.0);
    let body = entity(&mut scene, id).box_collider.as_mut().unwrap();
    body.center.y = 0.3;
    body.size.y = 0.8;
    let mut world = PhysicsWorld::new();
    world.set_velocity(id, -Vec3::Y * 100.0);
    world.step(&mut scene, 0.1);
    near(scene.world_position(id).y, top.y + 0.1);
    // Changing a collider to a trigger invalidates the static index immediately;
    // a trigger must not hold up an object dropped through it.
    entity(&mut scene, platform)
        .box_collider
        .as_mut()
        .unwrap()
        .is_trigger = true;
    world.set_velocity(id, -Vec3::Y * 100.0);
    world.step(&mut scene, 0.1);
    near(scene.world_position(id).y, 0.1);
    // Turning it back into a solid and editing its parent moves contact to the new site.
    entity(&mut scene, platform)
        .box_collider
        .as_mut()
        .unwrap()
        .is_trigger = false;
    entity(&mut scene, p).position.x += 9.0;
    entity(&mut scene, id).position = top + Vec3::new(9.0, 2.0, 0.0);
    world.set_velocity(id, -Vec3::Y * 100.0);
    world.step(&mut scene, 0.1);
    near(scene.world_position(id).y, top.y + 0.1);
}

#[test]
fn dynamic_parent_does_not_collide_with_its_attachment_or_double_step_child() {
    let mut scene = blank();
    let parent = mover(&mut scene, Vec3::new(0.0, 4.0, 0.0));
    let root = entity(&mut scene, parent);
    root.rotation_deg.y = 90.0;
    root.scale = Vec3::new(2.0, 2.0, 2.0);
    let attachment = solid(
        &mut scene,
        "Collider on moving model",
        Vec3::ZERO,
        Vec3::ONE,
    );
    assert!(scene.set_parent(attachment, Some(parent)));
    let child = mover(&mut scene, Vec3::X * 2.0);
    assert!(scene.set_parent(child, Some(parent)));
    let before = scene.world_position(child);
    let mut world = PhysicsWorld::new();
    world.gravity = Vec3::ZERO;
    world.set_velocity(parent, Vec3::X * 10.0);
    world.set_velocity(child, Vec3::Z * 5.0);
    world.step(&mut scene, 0.1);
    near(scene.world_position(parent).x, 1.0);
    assert!(
        scene
            .world_position(child)
            .abs_diff_eq(before + Vec3::Z * 0.5, 0.001)
    );
}

#[test]
fn embedded_box_recovers_and_can_move_away_without_sticking() {
    let mut scene = blank();
    solid(
        &mut scene,
        "Wall",
        Vec3::new(2.0, 3.0, 0.0),
        Vec3::new(0.2, 4.0, 8.0),
    );
    let id = mover(&mut scene, Vec3::new(1.7, 3.0, 0.0));
    let mut world = PhysicsWorld::new();
    world.gravity = Vec3::ZERO;
    world.step(&mut scene, 0.016);
    near(scene.world_position(id).x, 1.4);
    world.set_velocity(id, Vec3::new(-5.0, 0.0, 1.0));
    world.step(&mut scene, 0.1);
    near(scene.world_position(id).x, 0.9);
    near(scene.world_position(id).z, 0.1);
}

#[test]
fn trigger_body_is_not_solid_and_no_collider_keeps_legacy_floor() {
    let mut scene = blank();
    solid(
        &mut scene,
        "Floor",
        Vec3::Y * 3.0,
        Vec3::new(20.0, 0.2, 20.0),
    );
    let trigger = mover(&mut scene, Vec3::Y * 6.0);
    entity(&mut scene, trigger)
        .box_collider
        .as_mut()
        .unwrap()
        .is_trigger = true;
    let no_shape = mover(&mut scene, Vec3::new(2.0, 6.0, 0.0));
    entity(&mut scene, no_shape).box_collider = None;
    let mut world = PhysicsWorld::new();
    for id in [trigger, no_shape] {
        world.set_velocity(id, -Vec3::Y * 100.0);
    }
    world.step(&mut scene, 0.1);
    assert!(scene.world_position(trigger).y < 0.0);
    near(scene.world_position(no_shape).y, 0.5);
}

#[test]
fn adjacent_platform_seam_is_not_an_invisible_wall() {
    let mut scene = blank();
    for x in [-2.0, 2.0] {
        solid(
            &mut scene,
            "Floor tile",
            Vec3::new(x, 2.0, 0.0),
            Vec3::new(4.0, 0.25, 4.0),
        );
    }
    let id = mover(&mut scene, Vec3::new(-1.0, 2.625, 0.0));
    let mut world = PhysicsWorld::new();
    world.set_velocity(id, Vec3::X * 25.0);
    world.step(&mut scene, 0.1);
    near(scene.world_position(id).x, 1.5);
    near(scene.world_position(id).y, 2.625);
}

#[test]
fn fast_diagonal_move_cannot_escape_through_the_join_of_two_walls() {
    let mut scene = blank();
    solid(
        &mut scene,
        "East wall",
        Vec3::new(2.0, 3.0, 0.0),
        Vec3::new(0.1, 6.0, 12.0),
    );
    solid(
        &mut scene,
        "North wall",
        Vec3::new(0.0, 3.0, 2.0),
        Vec3::new(12.0, 6.0, 0.1),
    );
    let id = mover(&mut scene, Vec3::Y * 3.0);
    let mut world = PhysicsWorld::new();
    world.gravity = Vec3::ZERO;
    world.set_velocity(id, Vec3::new(100.0, 0.0, 100.0));
    world.step(&mut scene, 0.1);
    let pos = scene.world_position(id);
    near(pos.x, 1.45);
    near(pos.z, 1.45);
    assert!(world.velocity(id).length() < 0.001);
}
