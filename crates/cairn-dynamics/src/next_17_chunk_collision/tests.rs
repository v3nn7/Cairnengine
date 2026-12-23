use super::*;
use crate::PhysicsWorld;
use cairn_scene::scene::{BoxColliderComponent, MeshKind, RigidbodyComponent, Scene};
use glam::Vec3;

struct Payload {
    coord: ChunkPos,
    version: u64,
    bounds: Vec<LocalBounds>,
}

const A: ChunkPos = [-1, 0, 0];
const B: ChunkPos = [0, 0, 0];
const ALL: CollisionBudget = CollisionBudget {
    chunks: usize::MAX,
    boxes: usize::MAX,
    retire: usize::MAX,
};
const ONE: CollisionBudget = CollisionBudget {
    chunks: 1,
    boxes: 1,
    retire: 0,
};

fn adapter() -> ChunkCollision<Payload> {
    ChunkCollision::new(
        16,
        |p: &Payload| ChunkInfo {
            coord: p.coord,
            origin: p.coord.map(|x| x.saturating_mul(16)),
            version: p.version,
            boxes: p.bounds.len(),
        },
        |p, i| p.bounds[i],
    )
}

fn chunk(coord: ChunkPos, version: u64, count: u8) -> Arc<Payload> {
    Arc::new(Payload {
        coord,
        version,
        bounds: (0..count).map(|x| ([x, 0, 0], [x + 1, 1, 1])).collect(),
    })
}

#[test]
fn oversized_replacement_waits_for_all_boxes_and_same_mesh_revision() {
    let mut c = adapter();
    let _ = c.update(&[], &[chunk(A, 1, 1)], ALL, |_| true);
    let next = chunk(A, 2, 3);
    let delta = c.update(&[], std::slice::from_ref(&next), ONE, |_| {
        panic!("partial publish")
    });
    assert_eq!((delta.boxes_read, delta.pending_chunks), (1, 1));
    assert!(delta.replaced.is_empty());
    let delta = c.update(&[], &[], ALL, |p| {
        assert_eq!(p.version, 2);
        false
    });
    assert_eq!(delta.boxes_read, 2);
    assert!(delta.replaced.is_empty());
    assert_eq!(c.active(A).unwrap().version, 1);
    assert_eq!(c.active_boxes(), 1);

    let delta = c.update(&[], &[], ONE, |_| true);
    assert_eq!(delta.boxes_read, 0);
    assert!(Arc::ptr_eq(&delta.replaced[0], &next));
    assert_eq!(c.active(A).unwrap().version, 2);
    assert_eq!(c.active_boxes(), 3);
    assert_eq!((delta.pending_chunks, delta.retired_boxes), (0, 1));
    assert_eq!(c.collect(1), 1);
    assert_eq!(c.collect(1), 0);
}

#[test]
fn unload_wins_over_pending_queued_duplicates_and_replayed_payloads() {
    let mut c = adapter();
    let _ = c.update(&[], &[chunk(A, 1, 2), chunk(B, 2, 1)], ALL, |_| true);
    let staged = chunk(A, 3, 4);
    let _ = c.update(&[], std::slice::from_ref(&staged), ONE, |_| false);
    assert_eq!(Arc::strong_count(&staged), 2);
    let conflict = chunk(A, 4, 1);
    let delta = c.update(
        &[A, A],
        std::slice::from_ref(&conflict),
        CollisionBudget::default(),
        |_| false,
    );
    assert_eq!(delta.removed, [A]);
    assert_eq!(delta.retired[0].version, 1);
    assert_eq!(delta.cancelled[0].version, 3);
    assert_eq!((delta.boxes_read, delta.boxes_freed), (0, 0));
    assert_eq!((delta.pending_chunks, delta.retired_boxes), (0, 3));
    assert_eq!(Arc::strong_count(&staged), 1);
    assert_eq!(c.active_boxes(), 1);
    assert!(c.active(A).is_none());
    assert_eq!(c.active(B).unwrap().version, 2);
    let delta = c.update(
        &[],
        &[staged, conflict],
        CollisionBudget { retire: 2, ..ALL },
        |_| true,
    );
    assert!(delta.replaced.is_empty());
    assert_eq!((delta.boxes_freed, delta.retired_boxes), (2, 1));
    let delta = c.update(&[], &[chunk(A, 5, 1)], ALL, |_| true);
    assert_eq!(
        (delta.boxes_reused, delta.boxes_freed, delta.retired_boxes),
        (1, 0, 0)
    );
    assert_eq!(c.active(A).unwrap().version, 5);
}

#[test]
fn newer_empty_payload_clears_even_when_upload_and_budget_are_blocked() {
    let mut c = adapter();
    let _ = c.update(&[], &[chunk(A, 1, 1)], ALL, |_| true);
    let _ = c.update(&[], &[chunk(A, 2, 2)], ALL, |_| false);
    let empty = chunk(A, 3, 0);
    let delta = c.update(
        &[],
        std::slice::from_ref(&empty),
        CollisionBudget::default(),
        |_| panic!(),
    );
    assert!(Arc::ptr_eq(&delta.replaced[0], &empty));
    assert!(delta.removed.is_empty());
    assert_eq!(delta.pending_chunks, 0);
    assert_eq!(delta.retired_boxes, 3);
    assert_eq!(c.active_boxes(), 0);
    assert!(c.active(A).is_none());
    let delta = c.update(&[], &[chunk(A, 2, 2)], ALL, |_| true);
    assert!(delta.replaced.is_empty());
    c.reset();
    let _ = c.update(&[], &[chunk(A, 1, 1)], ALL, |_| true);
    assert_eq!(c.active(A).unwrap().version, 1);
}

#[test]
fn unsorted_changes_coalesce_and_large_jobs_yield_to_neighbours() {
    let mut c = adapter();
    let delta = c.update(
        &[],
        &[
            chunk(B, 4, 1),
            chunk(A, 3, 4),
            chunk(A, 1, 0),
            chunk(B, 2, 4),
        ],
        ONE,
        |_| true,
    );
    assert_eq!((delta.chunks_visited, delta.pending_chunks), (1, 2));
    assert!(delta.replaced.is_empty());
    let delta = c.update(&[], &[chunk(A, 5, 2)], ONE, |_| true);
    assert_eq!(delta.replaced[0].coord, B);
    assert_eq!(delta.cancelled[0].version, 3);
    assert_eq!(delta.boxes_reused, 1);
    assert_eq!(delta.retired_boxes, 0);
    assert_eq!(delta.pending_chunks, 1);
    let delta = c.update(&[], &[], ALL, |_| true);
    assert_eq!((delta.boxes_read, delta.chunks_visited), (2, 1));
    assert_eq!(delta.replaced[0].version, 5);
    assert_eq!(c.active_boxes(), 3);
}

#[test]
fn continuous_edits_reuse_detached_entities_without_growing_the_backlog() {
    let mut c = adapter();
    let mut reused = 0;
    for version in 1..=512 {
        let frame = c.update(
            &[],
            &[chunk(A, version, 16)],
            CollisionBudget { retire: 0, ..ALL },
            |_| true,
        );
        assert_eq!(frame.boxes_read, 16);
        assert_eq!(frame.boxes_freed, 0);
        assert!(frame.retired_boxes <= 16);
        assert_eq!(c.active_boxes(), 16);
        reused += frame.boxes_reused;
        if version > 1 {
            assert_eq!(frame.retired[0].version, version - 1);
        }
    }
    assert_eq!(reused, (512 - 2) * 16);
    let cleared = c.update(&[A], &[], CollisionBudget::default(), |_| false);
    assert_eq!(cleared.retired_boxes, 32);
    assert_eq!(c.collect(usize::MAX), 32);
    assert_eq!(c.active_boxes(), 0);
}

#[test]
fn bad_bounds_discard_only_the_staging_batch() {
    let mut c = adapter();
    let _ = c.update(&[], &[chunk(A, 1, 1)], ALL, |_| true);
    for (version, bad) in [
        (2, ([0; 3], [0; 3])),
        (3, ([3; 3], [1; 3])),
        (4, ([0; 3], [17; 3])),
    ] {
        let mut payload = chunk(A, version, 2);
        Arc::get_mut(&mut payload).unwrap().bounds[1] = bad;
        let delta = c.update(&[], &[payload], ALL, |_| panic!());
        assert!(matches!(
            delta.rejected.as_slice(),
            [InvalidChunk::Bounds { index: 1, .. }]
        ));
        assert_eq!((delta.boxes_read, delta.boxes_freed), (2, 1));
        assert_eq!(delta.pending_chunks, 0);
        assert_eq!(c.active(A).unwrap().version, 1);
    }
    let delta = c.update(&[], &[chunk([i32::MAX; 3], 5, 1)], ALL, |_| true);
    assert!(matches!(
        delta.rejected.as_slice(),
        [InvalidChunk::Header(_)]
    ));
    assert_eq!(delta.boxes_read, 0);
}

#[test]
fn real_scene_step_respects_rebasing_and_unload_without_persisting_entities() {
    let far = [100_000_000, -10, -100_000_000];
    let anchor = far.map(|x| x * 16 + 1);
    let payload = Arc::new(Payload {
        coord: far,
        version: 1,
        bounds: vec![([1, 2, 1], [3, 4, 3]), ([8; 3], [9; 3])],
    });
    let mut c = adapter();
    let other = chunk([far[0] - 1, far[1], far[2]], 2, 1);
    let _ = c.update(&[], &[payload, other], ALL, |_| true);
    let mut scene = Scene::default_demo();
    let mut body = Entity::new(u64::MAX, "probe", Vec3::new(1., 7., 1.), MeshKind::Cube);
    body.rigidbody = Some(RigidbodyComponent::default());
    body.box_collider = Some(BoxColliderComponent::default());
    body.parent_id = Some(u64::MAX - 1);
    scene.entities = vec![body];
    let mut world = PhysicsWorld::new();
    world.ground_y = -50.;
    world.set_velocity(u64::MAX, -80. * Vec3::Y);
    for _ in 0..4 {
        c.step(&mut world, &mut scene, anchor, 0.1);
        assert_eq!(scene.entities.len(), 1);
        assert_eq!(scene.entities[0].id, u64::MAX);
        assert_eq!(scene.entities[0].parent_id, Some(u64::MAX - 1));
        assert!((scene.entities[0].position.y - 3.5).abs() < 0.002);
    }
    let delta = c.update(&[far], &[], CollisionBudget::default(), |_| false);
    assert_eq!(delta.retired_boxes, 2);
    world.set_velocity(u64::MAX, -80. * Vec3::Y);
    c.step(&mut world, &mut scene, anchor, 0.1);
    assert!(scene.entities[0].position.y < 0.);
    assert_eq!(scene.entities.len(), 1);
}
