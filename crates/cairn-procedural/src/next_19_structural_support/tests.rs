use super::*;
use crate::{voxel_runtime::TerrainRuntime, voxel_terrain::surface_height};

const BEAM: VoxelId = 81;
const PIN: VoxelId = 82;
const EXCLUDED: VoxelId = 83;

fn policy(_: Cell, id: VoxelId) -> Role {
    match id {
        BEAM | u16::MAX => Role::Member,
        PIN => Role::Foundation,
        _ => Role::Ignore,
    }
}

fn positions(group: &UnsupportedCluster) -> Vec<Cell> {
    group.members.iter().map(|e| e.position).collect()
}

#[test]
fn bridge_crosses_two_seams_and_loses_only_its_last_support() {
    let mut runtime = TerrainRuntime::new(13);
    let span: Vec<_> = (-2..=17).map(|x| [x, 80, 0]).collect();
    let left = [-2, 79, 0];
    let right = [17, 79, 0];
    for &p in &span {
        assert!(runtime.set_voxel(p, BEAM));
    }
    runtime.set_voxel(left, PIN);
    runtime.set_voxel(right, PIN);
    runtime.tick([0, 5, 0], 0, 0, 1, 0).unwrap();
    assert_eq!(runtime.world().resident_len(), 1);
    let (mut graph, initial) = SupportGraph::with_policy(runtime.world(), policy);
    assert_eq!(initial.checked, span.len());
    assert!(initial.unsupported.is_empty());
    assert_eq!(graph.support_at(span[0]), Some(Support::Direct));
    assert_eq!(graph.support_at([0, 80, 0]), Some(Support::Connected));

    runtime.set_voxel(left, AIR_ID);
    let first = graph.after_edits(runtime.world(), [left]);
    assert!(first.unsupported.is_empty());
    assert_eq!(graph.support_at(span[0]), Some(Support::Connected));

    runtime.tick([50, 5, 0], 0, 0, 2, 0).unwrap();
    runtime.set_voxel(right, AIR_ID);
    let save = runtime.snapshot();
    let dirty = runtime.world().dirty_len();
    let last = graph.after_edits(runtime.world(), [right, right]);
    assert_eq!(last.unsupported.len(), 1);
    assert!(last.unsupported[0].lost_support);
    assert_eq!(positions(&last.unsupported[0]), span);
    assert_eq!(runtime.snapshot(), save);
    assert_eq!(runtime.world().dirty_len(), dirty);
    assert_eq!(
        graph.after_edits(runtime.world(), [right]),
        SupportReport::default()
    );

    let loaded = TerrainRuntime::from_snapshot(save).unwrap();
    let (_, boot) = SupportGraph::with_policy(loaded.world(), policy);
    assert_eq!(positions(&boot.unsupported[0]), span);
    assert!(!boot.unsupported[0].lost_support);

    runtime.set_voxel(right, PIN);
    let repair = graph.after_edits(runtime.world(), [right]);
    assert!(repair.unsupported.is_empty());
    assert_eq!(graph.support_at(span[0]), Some(Support::Connected));
}

#[test]
fn removing_one_hub_visits_every_branch_and_skips_distant_components() {
    let mut world = VoxelWorld::new(42);
    let hub = [0, 100, 0];
    let mut arms: Vec<_> = neighbours(hub).collect();
    arms.sort_unstable();
    for &p in &arms {
        world.set_voxel(p, BEAM);
    }
    world.set_voxel(hub, BEAM);
    world.set_voxel([0, 98, 0], PIN);
    world.set_voxel([500, 100, 0], BEAM);
    let (mut graph, initial) = SupportGraph::with_policy(&world, policy);
    assert_eq!(initial.unsupported.len(), 1); // distant floating member
    world.set_voxel(hub, AIR_ID);
    let cut = graph.after_edits(&world, [hub]);
    assert_eq!(graph.support_at(hub), None);
    assert_eq!(cut.checked, 6);
    arms.retain(|&p| p != [0, 99, 0]);
    assert_eq!(cut.unsupported.len(), 5);
    for (cluster, arm) in cut.unsupported.iter().zip(arms) {
        assert_eq!(positions(cluster), [arm]);
        assert!(cluster.lost_support);
    }
    assert_eq!(graph.support_at([0, 99, 0]), Some(Support::Direct));
}

#[test]
fn excavation_and_restoration_of_generated_ground_at_negative_height() {
    let mut world = VoxelWorld::new(0);
    let h = surface_height(world.seed(), 0, 0);
    assert!(h < 0);
    let ground = [0, h, 0];
    let top = [0, h + 1, 0];
    let original = world.voxel(ground);
    for n in neighbours(top).filter(|&n| n != ground) {
        world.set_voxel(n, AIR_ID);
    }
    world.set_voxel(top, u16::MAX);
    let (mut graph, initial) = SupportGraph::new(&world);
    assert_eq!(initial.checked, 1);
    assert_eq!(graph.support_at(ground), None);
    assert_eq!(graph.support_at(top), Some(Support::Direct));

    world.set_voxel(ground, AIR_ID);
    let cut = graph.after_edits(&world, [ground]);
    assert_eq!(
        cut.unsupported[0].members,
        [VoxelEdit {
            position: top,
            value: u16::MAX
        }]
    );
    assert!(cut.unsupported[0].lost_support);
    world.set_voxel(ground, original);
    assert!(graph.after_edits(&world, [ground]).unsupported.is_empty());
    assert_eq!(graph.support_at(top), Some(Support::Direct));
}

#[test]
fn ignored_solids_are_neither_supports_nor_cluster_members() {
    let mut world = VoxelWorld::new(8);
    let link = [0, 64, 0];
    let tip = [1, 64, 0];
    world.set_voxel([-1, 64, 0], PIN);
    world.set_voxel(link, BEAM);
    world.set_voxel(tip, BEAM);
    world.set_voxel([2, 64, 0], EXCLUDED);
    let (mut graph, _) = SupportGraph::with_policy(&world, policy);
    world.set_voxel(link, EXCLUDED);
    let save = world.snapshot();
    let cut = graph.after_edits(&world, [link]);
    assert_eq!(positions(&cut.unsupported[0]), [tip]);
    assert_eq!(graph.support_at(link), None);
    assert_eq!(graph.support_at([2, 64, 0]), None);
    assert_eq!(world.snapshot(), save);
    world.set_voxel(tip, u16::MAX);
    let repaint = graph.after_edits(&world, [tip]);
    assert!(!repaint.unsupported[0].lost_support);
    assert_eq!(repaint.unsupported[0].members[0].value, u16::MAX);
}

#[test]
fn a_loop_needs_a_face_contact_and_a_batch_sees_only_final_occupancy() {
    let mut world = VoxelWorld::new(11);
    let (mut graph, _) = SupportGraph::with_policy(&world, policy);
    let ring = [[-1, 80, -1], [-1, 80, 0], [0, 80, -1], [0, 80, 0]];
    let diagonal = [1, 80, 1];
    world.set_voxel(diagonal, PIN);
    for &p in &ring {
        world.set_voxel(p, BEAM);
    }
    let floating = graph.after_edits(&world, ring.into_iter().rev().chain([diagonal]));
    assert_eq!(positions(&floating.unsupported[0]), ring);
    assert!(!floating.unsupported[0].lost_support);
    let a = [-1, 79, 0];
    let b = [0, 81, -1];
    world.set_voxel(a, PIN);
    assert!(graph.after_edits(&world, [a]).unsupported.is_empty());
    world.set_voxel(a, AIR_ID);
    world.set_voxel(b, PIN);
    let moved = graph.after_edits(&world, [b, a, b]);
    assert_eq!(moved.checked, ring.len());
    assert!(moved.unsupported.is_empty());
    assert_eq!(graph.support_at(ring[1]), Some(Support::Connected));
    assert_eq!(graph.support_at(ring[2]), Some(Support::Direct));
}

#[test]
fn coordinate_limits_do_not_wrap_and_overlay_preserves_relative_positions() {
    let mut world = VoxelWorld::new(4);
    let p = [i32::MIN, i32::MAX, i32::MAX];
    let q = [i32::MIN + 1, i32::MAX, i32::MAX];
    let distant = [i32::MAX; 3];
    world.set_voxel(distant, PIN);
    world.set_voxel(p, BEAM);
    world.set_voxel(q, BEAM);
    let (mut graph, initial) = SupportGraph::with_policy(&world, policy);
    assert_eq!(positions(&initial.unsupported[0]), [p, q]);
    assert_eq!(
        graph.debug_instances(p).collect::<Vec<_>>(),
        [[0., 0., 0., 1.], [1., 0., 0., 0.]]
    );
    let pin = [i32::MIN, i32::MAX - 1, i32::MAX];
    world.set_voxel(pin, PIN);
    assert!(graph.after_edits(&world, [pin]).unsupported.is_empty());
    assert_eq!(
        graph.debug_instances(p).collect::<Vec<_>>(),
        [[0., 0., 0., 17.], [1., 0., 0., 8.]]
    );
}

#[test]
fn mixed_batches_match_full_rebuilds_and_report_each_lost_member_once() {
    let mut world = VoxelWorld::new(42);
    let (mut graph, _) = SupportGraph::with_policy(&world, policy);
    let cells: Vec<_> = (0..48)
        .map(|i| [i % 4 - 2, 79 + i / 16, i / 4 % 4 - 2])
        .collect();
    let mut random = 9u32;
    for _ in 0..120 {
        let before: BTreeSet<_> = cells
            .iter()
            .copied()
            .filter(|&p| {
                matches!(
                    graph.support_at(p),
                    Some(Support::Direct | Support::Connected)
                )
            })
            .collect();
        let mut edits = Vec::new();
        for _ in 0..5 {
            random = random.wrapping_mul(1664525).wrapping_add(1013904223);
            let cell = cells[(random as usize >> 8) % cells.len()];
            let material =
                [AIR_ID, BEAM, BEAM, PIN, EXCLUDED, u16::MAX][(random >> 24) as usize % 6];
            world.set_voxel(cell, material);
            edits.push(cell);
        }
        let delta = graph.after_edits(&world, edits);
        let (rebuilt, all) = SupportGraph::with_policy(&world, policy);
        let mut reported = BTreeSet::new();
        for group in delta.unsupported {
            assert!(
                all.unsupported
                    .iter()
                    .any(|full| full.members == group.members)
            );
            assert_eq!(
                group.lost_support,
                group.members.iter().any(|m| before.contains(&m.position))
            );
            for member in group.members {
                assert!(reported.insert(member.position));
            }
        }
        for &p in &cells {
            assert_eq!(graph.support_at(p), rebuilt.support_at(p));
            if before.contains(&p) && rebuilt.support_at(p) == Some(Support::Unsupported) {
                assert!(reported.contains(&p));
            }
        }
    }
}
