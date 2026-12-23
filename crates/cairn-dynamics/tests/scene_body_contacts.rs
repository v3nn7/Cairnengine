//! Independent, headless checks through the same public step that Play/Step use.
use cairn_dynamics::PhysicsWorld;
use cairn_scene::scene::{BoxColliderComponent, Entity, RigidbodyComponent, Scene};
use glam::Vec3;

fn blank() -> Scene {
    let mut s = Scene::default_demo();
    s.entities.clear();
    s
}
fn ent(s: &mut Scene, id: u64) -> &mut Entity {
    s.entities.iter_mut().find(|e| e.id == id).unwrap()
}
fn add(s: &mut Scene, pos: Vec3, size: Vec3, mass: Option<f32>) -> u64 {
    let id = s.add_cube("Box", pos);
    let e = ent(s, id);
    e.box_collider = Some(BoxColliderComponent {
        size,
        ..Default::default()
    });
    e.rigidbody = mass.map(|mass| RigidbodyComponent {
        mass,
        drag: 0.0,
        ..Default::default()
    });
    id
}
fn crate_at(s: &mut Scene, x: f32, y: f32, mass: f32) -> u64 {
    add(s, Vec3::new(x, y, 0.0), Vec3::ONE, Some(mass))
}
fn floating() -> PhysicsWorld {
    let mut w = PhysicsWorld::new();
    w.gravity = Vec3::ZERO;
    w
}
fn near(a: f32, b: f32) {
    assert!((a - b).abs() < 0.003, "expected {b}, got {a}");
}

#[test]
fn two_fast_boxes_do_not_pass_through_each_other_between_frames() {
    let mut scene = blank();
    let a = crate_at(&mut scene, -4.5, 4.0, 1.0);
    let b = crate_at(&mut scene, 4.5, 4.0, 1.0);
    let mut world = floating();
    world.set_velocity(a, Vec3::X * 120.0);
    world.set_velocity(b, -Vec3::X * 120.0);
    world.step(&mut scene, 0.1);
    near(scene.world_position(a).x, -0.5);
    near(scene.world_position(b).x, 0.5);
    near(world.velocity(a).x, 0.0);
    near(world.velocity(b).x, 0.0);
}

#[test]
fn mass_weighted_impact_shares_momentum_and_respects_time_before_contact() {
    let mut scene = blank();
    let a = crate_at(&mut scene, 0.0, 5.0, 3.0);
    let b = crate_at(&mut scene, 1.5, 5.0, 1.0);
    let mut world = floating();
    world.set_velocity(a, Vec3::X * 12.0);
    world.step(&mut scene, 0.1);
    near(world.velocity(a).x, 9.0);
    near(world.velocity(b).x, 9.0);
    near(3.0 * world.velocity(a).x + world.velocity(b).x, 36.0);
    near(scene.world_position(a).x, 1.025);
    near(scene.world_position(b).x, 2.025);
}

#[test]
fn resting_stack_supports_a_heavy_box_on_light_boxes() {
    let mut scene = blank();
    add(
        &mut scene,
        Vec3::new(0.0, 1.9, 0.0),
        Vec3::new(9.0, 0.2, 9.0),
        None,
    );
    let bottom = crate_at(&mut scene, 0.0, 2.5, 0.25);
    let middle = crate_at(&mut scene, 0.0, 3.5, 1.0);
    let top = crate_at(&mut scene, 0.0, 6.0, 25.0);
    let mut world = PhysicsWorld::new();
    for _ in 0..300 {
        world.step(&mut scene, 1.0 / 60.0);
    }
    for (id, y) in [(bottom, 2.5), (middle, 3.5), (top, 4.5)] {
        near(scene.world_position(id).y, y);
        near(world.velocity(id).y, 0.0);
    }
    // Editing away the support must not leave the pile frozen in mid-air.
    scene.entities[0].box_collider.as_mut().unwrap().is_trigger = true;
    for _ in 0..180 {
        world.step(&mut scene, 1.0 / 60.0);
    }
    near(scene.world_position(bottom).y, 0.5);
    near(scene.world_position(middle).y, 1.5);
    near(scene.world_position(top).y, 2.5);
}

#[test]
fn a_light_box_pinned_to_a_thin_wall_cannot_be_pushed_through_it() {
    let mut scene = blank();
    add(
        &mut scene,
        Vec3::new(3.0, 3.0, 0.0),
        Vec3::new(0.02, 6.0, 10.0),
        None,
    );
    let light = crate_at(&mut scene, 2.489, 3.0, 0.2);
    let heavy = crate_at(&mut scene, 0.0, 3.0, 500.0);
    let unrelated = crate_at(&mut scene, 100.0, 3.0, 1.0);
    let mut world = floating();
    world.set_velocity(heavy, Vec3::X * 80.0);
    world.set_velocity(unrelated, Vec3::Z * 5.0);
    world.step(&mut scene, 0.1);
    near(scene.world_position(light).x, 2.49);
    near(scene.world_position(heavy).x, 1.49);
    near(world.velocity(light).x, 0.0);
    near(world.velocity(heavy).x, 0.0);
    near(scene.world_position(unrelated).z, 0.5);
}

#[test]
fn existing_overlap_recovers_by_inverse_mass_without_injecting_velocity() {
    let mut scene = blank();
    let a = crate_at(&mut scene, 0.0, 4.0, 4.0);
    let b = crate_at(&mut scene, 0.6, 4.0, 1.0);
    let mut world = floating();
    world.step(&mut scene, 0.02);
    near(scene.world_position(a).x, -0.08);
    near(scene.world_position(b).x, 0.92);
    near(world.velocity(a).length() + world.velocity(b).length(), 0.0);
    world.set_velocity(a, -Vec3::X);
    world.set_velocity(b, Vec3::X);
    world.step(&mut scene, 0.1);
    near(world.velocity(a).x, -1.0);
    near(world.velocity(b).x, 1.0);
}

#[test]
fn a_rotated_dynamic_beam_does_not_hit_the_empty_corner_of_its_bounds() {
    let mut scene = blank();
    let beam = add(
        &mut scene,
        Vec3::Y * 4.0,
        Vec3::new(8.0, 0.2, 0.3),
        Some(2.0),
    );
    ent(&mut scene, beam).rotation_deg.y = 45.0;
    let id = add(&mut scene, Vec3::new(2.0, 7.0, 2.0), Vec3::ONE, Some(1.0));
    let mut world = floating();
    world.set_velocity(id, -Vec3::Y * 50.0);
    world.step(&mut scene, 0.1);
    near(scene.world_position(id).y, 2.0);
    near(world.velocity(beam).length(), 0.0);
}

#[test]
fn sensor_is_not_a_dynamic_solid_and_storage_order_does_not_change_results() {
    let mut s = blank();
    let heavy = crate_at(&mut s, -2.0, 5.0, 3.0);
    let b = crate_at(&mut s, 0.0, 5.0, 1.0);
    let c = crate_at(&mut s, 1.0, 5.0, 1.0);
    let sensor = crate_at(&mut s, -1.0, 5.0, 800.0);
    ent(&mut s, sensor)
        .box_collider
        .as_mut()
        .unwrap()
        .is_trigger = true;
    let mut reversed = s.clone();
    reversed.entities.reverse();
    let mut a_world = floating();
    let mut b_world = floating();
    for w in [&mut a_world, &mut b_world] {
        w.set_velocity(heavy, Vec3::X * 30.0);
    }
    for _ in 0..3 {
        a_world.step(&mut s, 0.04);
        b_world.step(&mut reversed, 0.04);
    }
    for id in [heavy, b, c, sensor] {
        assert!(
            s.world_position(id)
                .abs_diff_eq(reversed.world_position(id), 1e-5)
        );
        assert!(a_world.velocity(id).abs_diff_eq(b_world.velocity(id), 1e-5));
    }
    near(s.world_position(sensor).x, -1.0);
    near(a_world.velocity(sensor).length(), 0.0);
    near(a_world.velocity(c).x, 18.0);
}

#[test]
fn spawn_overlap_pushing_into_a_previously_separate_neighbour_resolves_this_frame() {
    let mut scene = blank();
    let a = crate_at(&mut scene, 0.0, 4.0, 1.0);
    let b = crate_at(&mut scene, 0.6, 4.0, 1.0);
    let c = crate_at(&mut scene, 1.65, 4.0, 1.0);
    let mut world = floating();
    world.step(&mut scene, 0.02);
    let (a, b, c) = (
        scene.world_position(a).x,
        scene.world_position(b).x,
        scene.world_position(c).x,
    );
    near(b - a, 1.0);
    near(c - b, 1.0);
    near(a + b + c, 2.25);
}
