//! Standalone rustc --test root using existing engine rlibs. Leave this
//! outside the dynamics module tree to avoid a second dylib dependency.

pub use cairn_dynamics::PhysicsWorld;
#[path = "mod.rs"]
pub mod next_17_chunk_collision;

use cairn_procedural::{
    voxel_chunk::{AIR_ID, CHUNK_SIZE},
    voxel_runtime::{ChunkPayload, TerrainRuntime},
};
use next_17_chunk_collision::{ChunkCollision, ChunkInfo, CollisionBudget};
use std::sync::Arc;

fn terrain_collision() -> ChunkCollision<ChunkPayload> {
    ChunkCollision::new(
        CHUNK_SIZE as u8,
        |p: &ChunkPayload| ChunkInfo {
            coord: p.coord,
            origin: p.origin,
            version: p.version,
            boxes: p.colliders.len(),
        },
        |p, i| (p.colliders[i].min, p.colliders[i].max),
    )
}

#[test]
fn buried_chunk_collides_without_surface_then_streams_out_with_no_cook() {
    let coord = [-5, -10, 7];
    let mut terrain = TerrainRuntime::new(42);
    let mut c = terrain_collision();
    let frame = terrain.tick(coord, 1, 1, 27, 27).unwrap();
    let buried = terrain.chunk(coord).unwrap();
    assert!(buried.surface.indices.is_empty());
    assert_eq!(buried.colliders.len(), 1);
    let budget = CollisionBudget {
        chunks: 27,
        boxes: 27,
        retire: 0,
    };
    let changed = c.update(&frame.removed, &frame.replaced, budget, |_| true);
    assert_eq!(changed.pending_chunks, 0);
    assert_eq!(changed.replaced.len(), 27);
    assert_eq!(c.active(coord).unwrap().version, buried.version);
    assert_eq!(c.active_boxes(), 27);

    let frame = terrain.tick([50, 2, 30], 0, 0, 28, 0).unwrap();
    assert_eq!(frame.removed.len(), 27);
    let changed = c.update(
        &frame.removed,
        &frame.replaced,
        CollisionBudget::default(),
        |_| false,
    );
    assert_eq!(c.active_boxes(), 0);
    assert_eq!(changed.retired_boxes, 27);
    assert_eq!(c.collect(10), 10);
    assert_eq!(c.collect(100), 17);
}

#[test]
fn removing_last_voxel_retires_a_published_and_a_partial_revision() {
    let coord = [-1, 20, 0];
    let mut terrain = TerrainRuntime::new(15);
    let mut c = terrain_collision();
    let one = CollisionBudget {
        chunks: 1,
        boxes: 1,
        retire: 0,
    };
    let frame = terrain.tick(coord, 0, 0, 1, 1).unwrap();
    let _ = c.update(&frame.removed, &frame.replaced, one, |_| true);

    assert!(terrain.set_voxel([-1, 320, 0], 1));
    let frame = terrain.tick(coord, 0, 0, 0, 1).unwrap();
    let inserted = c.update(&frame.removed, &frame.replaced, one, |_| true);
    assert!(Arc::ptr_eq(&inserted.replaced[0], &frame.replaced[0]));
    assert_eq!(c.active_boxes(), 1);

    assert!(terrain.set_voxel([-4, 320, 0], 1));
    let frame = terrain.tick(coord, 0, 0, 0, 1).unwrap();
    let staged = c.update(&frame.removed, &frame.replaced, one, |_| true);
    assert_eq!(staged.pending_chunks, 1);
    assert_eq!(
        c.active(coord).unwrap().version,
        inserted.replaced[0].version
    );

    assert!(terrain.set_voxel([-1, 320, 0], AIR_ID));
    assert!(terrain.set_voxel([-4, 320, 0], AIR_ID));
    let empty = terrain.tick(coord, 0, 0, 0, 1).unwrap();
    let changed = c.update(
        &empty.removed,
        &empty.replaced,
        CollisionBudget::default(),
        |_| false,
    );
    assert_eq!(changed.pending_chunks, 0);
    assert_eq!(changed.retired_boxes, 2);
    assert!(changed.replaced[0].colliders.is_empty());
    assert!(c.active(coord).is_none());
    let replay = c.update(&[], &frame.replaced, one, |_| true);
    assert!(replay.replaced.is_empty());
    assert_eq!(c.active_boxes(), 0);
}

#[test]
fn terrain_edit_changes_the_actual_solver_contact_only_after_publication() {
    use cairn_scene::scene::{BoxColliderComponent, RigidbodyComponent, Scene};
    use glam::Vec3;

    let mut c = terrain_collision();
    let mut terrain = TerrainRuntime::new(1);
    let coord = [0, -10, 0];
    let initial = terrain.tick(coord, 0, 0, 1, 1).unwrap();
    let anchor = initial.replaced[0].origin;
    let one = CollisionBudget {
        chunks: 1,
        boxes: 1,
        retire: 0,
    };
    let _ = c.update(&initial.removed, &initial.replaced, one, |_| true);
    let mut scene = Scene::default_demo();
    scene.entities.clear();
    let body = scene.add_cube("probe", Vec3::new(1.5, 20., 1.5));
    scene.entities[0].rigidbody = Some(RigidbodyComponent::default());
    scene.entities[0].box_collider = Some(BoxColliderComponent {
        size: Vec3::splat(0.5),
        ..Default::default()
    });
    let mut world = PhysicsWorld::new();
    let mut drop_probe = |c: &mut ChunkCollision<ChunkPayload>| {
        world.set_velocity(body, -80. * Vec3::Y);
        c.step(&mut world, &mut scene, anchor, 0.1);
        assert_eq!(scene.entities.len(), 1);
        scene.entities[0].position.y
    };
    assert!((drop_probe(&mut c) - 16.25).abs() < 0.002);

    assert!(terrain.set_voxel([1, -145, 1], AIR_ID));
    let dig = terrain.tick(coord, 0, 0, 0, 1).unwrap();
    let staged = c.update(&dig.removed, &dig.replaced, one, |_| true);
    assert_eq!(staged.pending_chunks, 1);
    assert!((drop_probe(&mut c) - 16.25).abs() < 0.002);
    let complete = CollisionBudget { boxes: 4096, ..one };
    let waiting = c.update(&[], &[], complete, |_| false);
    assert_eq!(waiting.pending_chunks, 1);
    assert!((drop_probe(&mut c) - 16.25).abs() < 0.002);
    let published = c.update(&[], &[], one, |p| p.version == dig.replaced[0].version);
    assert_eq!(published.retired[0].version, initial.replaced[0].version);
    assert!((drop_probe(&mut c) - 15.25).abs() < 0.002);
}

#[test]
fn checkerboard_progresses_across_small_box_budgets() {
    let mut terrain = TerrainRuntime::new(1);
    let mut c = terrain_collision();
    let coord = [0, 20, 0];
    let first = terrain.tick(coord, 0, 0, 1, 1).unwrap();
    let budget = CollisionBudget {
        chunks: 1,
        boxes: 37,
        retire: 0,
    };
    let _ = c.update(&first.removed, &first.replaced, budget, |_| true);
    for x in 0..16 {
        for y in 320..336 {
            for z in 0..16 {
                if (x + y + z) % 2 == 0 {
                    assert!(terrain.set_voxel([x, y, z], 1));
                }
            }
        }
    }
    let frame = terrain.tick(coord, 0, 0, 0, 1).unwrap();
    assert_eq!(frame.replaced[0].colliders.len(), 2048);
    let mut total = 0;
    for i in 0..2048usize.div_ceil(37) {
        let input: &[_] = if i == 0 { &frame.replaced } else { &[] };
        let d = c.update(&[], input, budget, |_| true);
        assert!(d.boxes_read <= 37);
        assert_eq!(d.chunks_visited, 1);
        total += d.boxes_read;
        if total < 2048 {
            assert!(d.replaced.is_empty());
            assert!(c.active(coord).is_none());
        } else {
            assert!(Arc::ptr_eq(&d.replaced[0], &frame.replaced[0]));
        }
    }
    assert_eq!(total, 2048);
    assert_eq!(c.active_boxes(), 2048);
}
