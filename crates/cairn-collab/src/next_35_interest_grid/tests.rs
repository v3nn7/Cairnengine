use super::*;

type Router = Grid<u32>;

fn router() -> Router {
    Grid::new(10.0).unwrap()
}

fn at(x: f32) -> [f32; 3] {
    [x, 2.0, 2.0]
}

// Independent of glam so the scheduler tests run without Cargo or a GPU.
fn visible(candidate: Candidate) -> bool {
    let [x, y, z, pin] = candidate.position_pin;
    let [cx, cy, cz, r] = candidate.center_radius;
    pin == 1.0 || (x - cx).powi(2) + (y - cy).powi(2) + (z - cz).powi(2) <= r * r
}

fn flush(grid: &mut Router, tick: u64) -> Report {
    grid.dispatch(tick, Budget::default(), visible, |_, _, _| true)
}

fn ids(grid: &Router, client: Id) -> Vec<Id> {
    grid.replica(client).unwrap().keys().copied().collect()
}

#[test]
fn nearby_cells_only_exact_3d_and_inclusive_hysteresis() {
    let mut grid = router();
    for i in 100..3100 {
        grid.put(i, at(i as f32 * 10.0), 0).unwrap();
    }
    grid.put(1, at(-10.0), 0).unwrap();
    grid.put(2, at(-0.01), 0).unwrap();
    grid.put(3, [-10.0, 6.0, 2.0], 0).unwrap();
    grid.put(4, [-5.0, 2.0, 7.1], 0).unwrap();
    grid.observe(7, at(-5.0), 5.0, 7.0).unwrap();
    let report = flush(&mut grid, 1);
    assert!(report.route_steps < 32);
    assert_eq!(report.checks, 4);
    assert_eq!(ids(&grid, 7), [1, 2]);
    grid.put(1, at(-12.0), 1).unwrap();
    grid.put(2, at(2.01), 1).unwrap();
    flush(&mut grid, 2);
    assert_eq!(ids(&grid, 7), [1]);
    assert_eq!(grid.replica(7).unwrap()[&1], 1);
    grid.put(2, at(1.0), 2).unwrap();
    flush(&mut grid, 3);
    assert_eq!(ids(&grid, 7), [1]);
    grid.observe(7, at(0.0), 5.0, 7.0).unwrap();
    flush(&mut grid, 4);
    assert_eq!(ids(&grid, 7), [2]);
    assert_eq!(flush(&mut grid, 5), Report::default());
}

#[test]
fn explicit_pins_are_idempotent_and_independent_of_spatial_interest() {
    let mut grid = router();
    grid.observe(1, at(0.0), 3.0, 4.0).unwrap();
    grid.observe(2, at(100.0), 1.0, 1.0).unwrap();
    grid.put(5, at(100.0), 7).unwrap();
    assert_eq!(grid.subscribe(99, 5), Err(GridError::UnknownClient));
    assert_eq!(grid.subscribe(1, 99), Err(GridError::UnknownEntity));
    assert_eq!(grid.subscribe(1, 5), Ok(true));
    assert_eq!(grid.subscribe(1, 5), Ok(false));
    assert_eq!(grid.subscribe(2, 5), Ok(true));
    assert_eq!(flush(&mut grid, 1).attempted_changes, 2);
    assert!(grid.unsubscribe(2, 5));
    assert!(!grid.unsubscribe(2, 5));
    assert_eq!(flush(&mut grid, 2).attempted_changes, 0);
    grid.put(5, at(100.0), 8).unwrap();
    assert_eq!(flush(&mut grid, 3).attempted_changes, 2);
    assert!(grid.unsubscribe(1, 5));
    assert_eq!(flush(&mut grid, 4).attempted_changes, 1);
    assert!(ids(&grid, 1).is_empty());
    assert_eq!(ids(&grid, 2), [5]);
    grid.subscribe(1, 5).unwrap();
    flush(&mut grid, 5);
    assert!(grid.remove_entity(5));
    assert!(!grid.remove_entity(5));
    assert!(grid.subscriptions(1).unwrap().is_empty());
    grid.put(5, at(100.0), 9).unwrap();
    flush(&mut grid, 6);
    assert!(ids(&grid, 1).is_empty());
    assert_eq!(grid.replica(2).unwrap()[&5], 9);
}

#[test]
fn blocked_delivery_rebases_from_last_accepted_frame_and_coalesces() {
    let mut grid = router();
    grid.observe(1, at(0.0), 4.0, 5.0).unwrap();
    grid.put(10, at(1.0), 1).unwrap();
    let first = grid.dispatch(1, Budget::default(), visible, |_, base, ops| {
        assert_eq!(base, None);
        assert_eq!(ops[0].after, Some(1));
        false
    });
    assert_eq!(first.blocked_frames, 1);
    assert!(ids(&grid, 1).is_empty());
    grid.put(10, at(1.0), 2).unwrap();
    flush(&mut grid, 2);
    for version in 3..500 {
        grid.put(10, at(1.0), version).unwrap();
    }
    assert_eq!(grid.jobs.len(), 1);
    let retry = grid.dispatch(7, Budget::default(), visible, |_, base, ops| {
        assert_eq!(base, Some(2));
        assert_eq!(
            ops,
            [Change {
                id: 10,
                before: Some(2),
                after: Some(499)
            }]
        );
        false
    });
    assert_eq!(retry.pending_pairs, 1);
    assert_eq!(grid.replica(1).unwrap()[&10], 2);
    grid.observe(1, at(1000.0), 1.0, 1.0).unwrap();
    grid.dispatch(8, Budget::default(), visible, |_, base, ops| {
        assert_eq!(base, Some(2));
        assert_eq!(
            ops,
            [Change {
                id: 10,
                before: Some(2),
                after: None
            }]
        );
        true
    });
    assert!(ids(&grid, 1).is_empty());
    grid.subscribe(1, 10).unwrap();
    for tick in [7, 8] {
        assert_eq!(flush(&mut grid, tick).accepted_frames, 0);
    }
    assert_eq!(flush(&mut grid, 9).attempted_changes, 1);
}

#[test]
fn constant_updates_cannot_starve_a_high_numbered_slot() {
    let mut grid = router();
    for peer in 0..SLOTS as u64 {
        grid.observe(peer, at(5.0), 1.0, 2.0).unwrap();
    }
    assert_eq!(
        grid.observe(999, at(5.0), 1.0, 2.0),
        Err(GridError::ClientLimit)
    );
    flush(&mut grid, 0);
    let budget = Budget {
        route_steps: 1,
        checks: 1,
        changes: 1,
        frames: 1,
        bytes: HEADER + ITEM,
        changes_per_frame: 1,
    };
    for tick in 1..=SLOTS as u64 {
        grid.put(1, at(5.0 + (tick % 2) as f32), tick as u32)
            .unwrap();
        let report = grid.dispatch(tick, budget, visible, |_, _, _| true);
        assert_eq!(report.route_steps, 1);
        assert_eq!(report.checks, 1);
        assert_eq!(report.accepted_frames, 1);
        assert_eq!(report.reserved_bytes, HEADER + ITEM);
    }
    for peer in 0..SLOTS as u64 {
        assert_eq!(ids(&grid, peer), [1]);
    }
}

#[test]
fn dense_cell_is_resumable_under_camera_motion_and_blocked_peers() {
    let mut grid = router();
    for id in 1..=80 {
        grid.put(id, at(5.0), 1).unwrap();
    }
    for client in [11, 22, 33] {
        grid.observe(client, at(5.0), 1.0, 2.0).unwrap();
    }
    let budget = Budget {
        route_steps: 3,
        checks: 2,
        frames: 1,
        changes: 2,
        changes_per_frame: 2,
        bytes: HEADER + ITEM * 2,
    };
    for tick in 1..=400 {
        grid.observe(22, at(5.0 + (tick % 2) as f32 * 0.25), 1.0, 2.0)
            .unwrap();
        let report = grid.dispatch(tick, budget, visible, |client, _, ops| {
            assert!(ops.len() <= 2);
            client != 11
        });
        assert!(report.route_steps <= 3 && report.checks <= 2);
        assert!(report.accepted_frames + report.blocked_frames <= 1);
        assert!(report.attempted_changes <= 2 && report.reserved_bytes <= budget.bytes);
    }
    assert!(ids(&grid, 11).is_empty());
    for client in [22, 33] {
        assert_eq!(ids(&grid, client).len(), 80);
    }
    for tick in 401..405 {
        flush(&mut grid, tick);
    }
    assert_eq!(ids(&grid, 11).len(), 80);
    assert_eq!(flush(&mut grid, 405), Report::default());
}

#[test]
fn invalid_inputs_are_atomic_and_zero_budgets_do_no_delivery_work() {
    assert!(matches!(Router::new(0.0), Err(GridError::InvalidCellSize)));
    assert!(matches!(
        Router::new(f32::NAN),
        Err(GridError::InvalidCellSize)
    ));
    let mut grid = router();
    grid.observe(5, at(1.0), 2.0, 4.0).unwrap();
    grid.put(7, at(1.0), 42).unwrap();
    assert_eq!(
        grid.observe(5, at(f32::NAN), 1.0, 2.0),
        Err(GridError::InvalidPosition)
    );
    assert_eq!(
        grid.observe(5, at(100.0), 1e6, 1e6),
        Err(GridError::ViewTooLarge)
    );
    assert_eq!(
        grid.observe(5, at(100.0), 1.0, f32::INFINITY),
        Err(GridError::InvalidRadius)
    );
    for x in [f32::INFINITY, -f32::MAX, f32::NAN] {
        assert_eq!(grid.put(7, at(x), 0), Err(GridError::InvalidPosition));
    }
    let zero = Budget {
        route_steps: 0,
        checks: 0,
        ..Budget::default()
    };
    let report = grid.dispatch(1, zero, visible, |_, _, _| panic!());
    assert_eq!(report.route_steps, 0);
    assert_eq!(report.checks, 0);
    let small = Budget {
        bytes: HEADER + ITEM - 1,
        ..Budget::default()
    };
    let report = grid.dispatch(2, small, visible, |_, _, _| panic!());
    assert_eq!(report.reserved_bytes, 0);
    assert_eq!(report.pending_pairs, 1);
    flush(&mut grid, 3);
    assert_eq!(grid.replica(5).unwrap()[&7], 42);
    assert_eq!(std::mem::size_of::<Candidate>(), 32);
    assert_eq!(std::mem::align_of::<Candidate>(), 16);
}

#[test]
fn disconnect_and_slot_reuse_never_inherit_pins_or_a_baseline() {
    let mut grid = router();
    let id = u64::MAX;
    grid.observe(1, at(5.0), 1.0, 2.0).unwrap();
    grid.put(id, at(100.0), 42).unwrap();
    grid.subscribe(1, id).unwrap();
    flush(&mut grid, 1);
    grid.put(id, at(100.0), 43).unwrap();
    assert!(grid.remove_client(1));
    assert!(!grid.remove_client(1));
    assert!(grid.audience.is_empty());
    grid.observe(2, at(5.0), 1.0, 2.0).unwrap();
    let report = grid.dispatch(2, Budget::default(), visible, |client, base, ops| {
        assert_eq!(client, 2);
        assert_eq!(base, None);
        assert!(ops.is_empty());
        true
    });
    assert_eq!(report.accepted_frames, 1);
    assert!(grid.subscriptions(2).unwrap().is_empty());
    assert!(grid.remove_client(2));
    assert!(grid.remove_entity(id));
    assert!(grid.cells.is_empty());
    assert!(grid.jobs.is_empty());
}

#[test]
fn rapid_spawn_removal_never_accumulates_unsent_ids() {
    let mut grid = router();
    grid.observe(1, at(0.0), 1.0, 1.0).unwrap();
    flush(&mut grid, 0);
    for id in 1..=1000 {
        grid.put(id, at(0.0), 1).unwrap();
        let report = grid.dispatch(id, Budget::default(), visible, |_, _, _| false);
        assert_eq!(report.pending_pairs, 1);
        assert!(grid.remove_entity(id));
        assert!(grid.peers[&1].pending.is_empty());
    }
    assert_eq!(flush(&mut grid, 1001), Report::default());
}

#[test]
fn full_replica_releases_space_before_admitting_smaller_ids() {
    let mut grid = router();
    for id in 1..=MAX_ENTITIES as u64 {
        grid.put(id, at(5.0), 1).unwrap();
    }
    assert_eq!(grid.put(0, at(5.0), 1), Err(GridError::EntityLimit));
    grid.observe(1, at(5.0), 1.0, 1.0).unwrap();
    let bulk = Budget {
        route_steps: 8192,
        checks: 8192,
        changes: 8192,
        changes_per_frame: 8192,
        bytes: 2 * 1024 * 1024,
        ..Budget::default()
    };
    let report = grid.dispatch(0, bulk, visible, |_, _, _| true);
    assert!(report.reserved_bytes <= 1024 * 1024);
    flush(&mut grid, 1);
    assert_eq!(grid.replica(1).unwrap().len(), MAX_ENTITIES);
    let removed = MAX_ENTITIES as u64;
    grid.remove_entity(removed);
    grid.put(0, at(5.0), 2).unwrap();
    let single = Budget {
        checks: 1,
        ..Budget::default()
    };
    for tick in 2..=5 {
        grid.dispatch(tick, single, visible, |_, _, _| true);
        assert!(grid.replica(1).unwrap().len() <= MAX_ENTITIES);
    }
    assert_eq!(grid.replica(1).unwrap()[&0], 2);
    assert!(!grid.replica(1).unwrap().contains_key(&removed));
}

#[test]
fn deterministic_churn_agrees_with_a_full_scan_after_each_tick() {
    let mut grid = router();
    let mut expected = BTreeMap::<Id, u32>::new();
    let mut positions = BTreeMap::new();
    let mut pins = BTreeSet::new();
    let mut seed = 3779u32;
    let mut random = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        seed >> 8
    };
    for tick in 1..=150 {
        let center = at((random() % 51) as f32 - 25.0);
        grid.observe(8, center, 6.0, 9.0).unwrap();
        for _ in 0..8 {
            let id = u64::from(random() % 75);
            match random() % 7 {
                0 => {
                    grid.remove_entity(id);
                    positions.remove(&id);
                    pins.remove(&id);
                }
                1 if positions.contains_key(&id) => {
                    grid.subscribe(8, id).unwrap();
                    pins.insert(id);
                }
                2 => {
                    grid.unsubscribe(8, id);
                    pins.remove(&id);
                }
                _ => {
                    let p = at((random() % 71) as f32 - 35.0);
                    let version = random();
                    positions.insert(id, (p, version));
                    grid.put(id, p, version).unwrap();
                }
            }
        }
        expected = positions
            .iter()
            .filter_map(|(&id, &(p, state))| {
                let radius = if expected.contains_key(&id) { 9.0 } else { 6.0 };
                (pins.contains(&id) || (p[0] - center[0]).abs() <= radius).then_some((id, state))
            })
            .collect();
        let budget = Budget {
            changes_per_frame: 80,
            ..Budget::default()
        };
        let report = grid.dispatch(tick, budget, visible, |_, _, _| true);
        assert_eq!(report.pending_jobs + report.pending_pairs, 0);
        assert_eq!(grid.replica(8).unwrap(), &expected, "tick {tick}");
        assert_eq!(grid.subscriptions(8).unwrap(), &pins);
    }
}
