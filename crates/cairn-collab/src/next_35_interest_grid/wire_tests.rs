//! These tests run in cairn-collab against its real wire types and codec.

use super::*;
use crate::network_sync::{
    DELTA_FLAGS, InterestManager, QuantizedQuat, WorldSnapshot, apply_replica_delta,
    decode_delta_json, encode_delta_json,
};

fn entity(x: f32, flags: u32) -> EntityState {
    EntityState {
        position: [x, 0.0, 0.0],
        flags,
        ..Default::default()
    }
}

#[test]
fn rejected_frame_does_not_advance_the_base_and_reentry_is_a_spawn() {
    let mut grid = InterestGrid::new(10.0).unwrap();
    grid.set_client_interest(1, Vec3::ZERO, 4.0, 5.0).unwrap();
    grid.upsert_entity(9, &entity(1.0, 1)).unwrap();
    let mut replica = None::<WorldSnapshot>;
    let mut send = |id: ClientId, frame: &SnapshotDelta| {
        assert_eq!(id, 1);
        assert_eq!(frame.base_tick, replica.as_ref().map(|w| w.tick));
        let delta = decode_delta_json(&encode_delta_json(frame).unwrap()).unwrap();
        match delta.target_tick {
            1 | 6 => assert_eq!(delta.spawned[&9].flags, delta.target_tick as u32),
            2 => return false,
            4 => {
                assert_eq!(delta.base_tick, Some(1));
                assert_eq!(delta.updated[&9].mask, DELTA_FLAGS);
                assert_eq!(delta.updated[&9].flags, Some(4));
            }
            5 => assert_eq!(delta.despawned, [9]),
            _ => panic!("unexpected frame"),
        }
        let base = replica.take().map(|w| w.entities).unwrap_or_default();
        replica = Some(apply_replica_delta(base, &delta, &QuantizationConfig::default()).unwrap());
        true
    };
    for (tick, x) in [(1, 1.0), (2, 2.0), (4, 1.0), (5, 6.0), (6, 1.0)] {
        grid.upsert_entity(9, &entity(x, tick as u32)).unwrap();
        let report = grid.pump(tick, Budget::default(), &mut send);
        assert_eq!(report.blocked_frames, usize::from(tick == 2));
        assert_eq!(report.attempted_changes, 1);
    }
    assert_eq!(replica.unwrap().entities[&9].flags, 6);
}

#[test]
fn spatial_results_match_the_existing_interest_manager() {
    let mut oracle = InterestManager::new();
    let mut grid = InterestGrid::new(8.0).unwrap();
    for tick in 0..24u64 {
        let center = Vec3::new(tick as f32 - 12.0, 1.0, 0.0);
        let exit = if tick % 3 == 0 { 1.0 } else { 7.0 };
        oracle.set_client_interest(1, center, 5.0, exit);
        grid.set_client_interest(1, center, 5.0, exit).unwrap();
        for id in 1..=40 {
            if (id + tick) % 7 == 0 {
                oracle.remove_entity(id);
                grid.remove_entity(id);
            } else {
                let state = entity(id as f32 - 22.0 + (tick % 4) as f32, 0);
                oracle.set_entity_position(id, state.position_vec3());
                grid.upsert_entity(id, &state).unwrap();
            }
        }
        oracle.update_client(1).unwrap();
        let report = grid.pump(tick, Budget::default(), |_, _| true);
        assert_eq!(report.pending_jobs + report.pending_pairs, 0);
        assert!(
            grid.replica(1)
                .unwrap()
                .keys()
                .eq(oracle.visible_entities(1).unwrap())
        );
    }
}

#[test]
fn wrapping_cursor_emits_ordered_despawns_and_suppresses_subquantum_motion() {
    let mut grid = InterestGrid::new(10.0).unwrap();
    grid.set_client_interest(1, Vec3::ZERO, 2.0, 3.0).unwrap();
    for id in 1..=3 {
        grid.upsert_entity(id, &entity(0.0, 0)).unwrap();
    }
    grid.pump(1, Budget::default(), |_, _| true);
    grid.upsert_entity(2, &entity(0.001, 0)).unwrap();
    assert_eq!(grid.pump(2, Budget::default(), |_, _| panic!()).checks, 1);
    for id in 1..=3 {
        grid.remove_entity(id);
    }
    let report = grid.pump(3, Budget::default(), |_, frame| {
        assert_eq!(frame.base_tick, Some(1));
        assert_eq!(frame.despawned, [1, 2, 3]);
        true
    });
    assert_eq!(report.accepted_frames, 1);
}

#[test]
fn compact_json_and_newline_fit_the_dispatch_reservation() {
    let state = QuantizedEntityState {
        position: [i16::MIN; 3],
        rotation: QuantizedQuat {
            largest_index: 3,
            components: [i16::MIN; 3],
        },
        velocity: [i16::MIN; 3],
        scale: [i16::MIN; 3],
        flags: u32::MAX,
    };
    let previous = EntityState::default().quantize(&QuantizationConfig::default());
    let mut delta = SnapshotDelta {
        base_tick: Some(u64::MAX - 1),
        target_tick: u64::MAX,
        spawned: Default::default(),
        updated: Default::default(),
        despawned: Vec::new(),
    };
    let len = |d: &SnapshotDelta| encode_delta_json(d).unwrap().len() + 1;
    let header = len(&delta);
    assert!(header <= routing::HEADER);
    for id in [u64::MAX - 10, u64::MAX - 9] {
        let before = len(&delta);
        delta.spawned.insert(id, state);
        assert!(len(&delta) - before <= routing::ITEM);
        let before = len(&delta);
        delta
            .updated
            .insert(id + 2, EntityDelta::diff(&previous, &state).unwrap());
        assert!(len(&delta) - before <= routing::ITEM);
        let before = len(&delta);
        delta.despawned.push(id + 4);
        assert!(len(&delta) - before <= routing::ITEM);
    }
}
