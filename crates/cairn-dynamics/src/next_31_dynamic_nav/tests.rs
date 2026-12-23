use super::*;

const HOME: Chunk = [0, 0, 0];

fn floor(y: usize) -> [u16; VOLUME] {
    let mut data = [0; VOLUME];
    data[y * COLUMNS..(y + 1) * COLUMNS].fill(1);
    data
}

fn setup(data: &[u16]) -> DynamicNav {
    let mut nav = DynamicNav::new(4, 2);
    nav.stage(HOME, 1, data).unwrap();
    assert_eq!(nav.rebuild(1), 1);
    nav
}

fn trip(start: Cell, goal: Cell) -> Request {
    Request {
        id: 1,
        start,
        goal,
        limits: Limits::default(),
    }
}

fn solve(nav: &mut DynamicNav, req: Request) -> Result<Path, Failure> {
    nav.submit(req).unwrap();
    let mut results = nav.advance(8192);
    assert_eq!(results.len(), 1);
    results.pop().unwrap().outcome
}

#[test]
fn snapshots_coalesce_in_place_and_rejections_leave_queue_unchanged() {
    let mut nav = DynamicNav::new(2, 1);
    let second = [1, 0, 0];
    let mut data = floor(0);
    assert_eq!(nav.stage(HOME, 1, &data), Ok(true));
    nav.stage(second, 2, &data).unwrap();
    data[3] = 0;
    assert_eq!(nav.stage(HOME, 3, &data), Ok(true));
    assert_eq!(nav.stage(HOME, 4, &data), Ok(false));
    assert_eq!(nav.stage(HOME, 3, &data), Err(StageError::OutOfOrder));
    assert_eq!(nav.stage(HOME, 5, &[]), Err(StageError::WrongVolume));
    assert_eq!(
        nav.stage([i32::MAX, 0, 0], 5, &data),
        Err(StageError::InvalidChunk)
    );
    assert_eq!(nav.stage([2, 0, 0], 5, &data), Err(StageError::Capacity));
    assert_eq!(nav.pending_chunks(), 2);
    assert_eq!(nav.rebuild(0), 0);
    assert_eq!(nav.next_upload(), Some((HOME, 3, data.as_slice())));
    assert_eq!(nav.rebuild(1), 1);
    assert_eq!(nav.next_upload().unwrap().0, second);
    assert!(nav.remove(second));
    assert_eq!(nav.resident_chunks(), 1);
    assert_eq!(nav.rebuild(10), 0);
    assert!(!nav.remove(second));
    assert_eq!(nav.stage(second, 2, &data), Err(StageError::OutOfOrder));
    assert_eq!(nav.stage(second, 5, &data), Ok(true));
}

#[test]
fn edit_reroutes_across_negative_seam_and_preserves_distant_path() {
    let mut flat = floor(0);
    let mut nav = setup(&flat);
    nav.stage([-1, 0, 0], 2, &flat).unwrap();
    nav.stage([4, 0, 0], 3, &flat).unwrap();
    nav.rebuild(2);
    let req = trip([-2, 1, 4], [1, 1, 4]);
    let route = solve(&mut nav, req).unwrap();
    assert_eq!(route.cost, 3);
    let far = solve(&mut nav, trip([68, 1, 4], [69, 1, 4])).unwrap();
    flat[4 * EDGE] = 0;
    nav.stage(HOME, 4, &flat).unwrap();
    assert!(!nav.is_current(&route));
    assert!(nav.is_current(&far));
    assert_eq!(nav.pending_chunks(), 1);
    nav.rebuild(1);
    let changed = solve(&mut nav, req).unwrap();
    assert_eq!(changed.cost, 5);
    assert!(!changed.cells.contains(&[0, 1, 4]));
    assert!(!nav.stage(HOME, 5, &flat).unwrap());
    assert!(nav.is_current(&changed));
    nav.remove(HOME);
    assert!(!nav.is_current(&changed));
    assert_eq!(solve(&mut nav, req), Err(Failure::BlockedGoal));
}

#[test]
fn headroom_crosses_vertical_seam_and_unloaded_space_is_closed() {
    let mut nav = setup(&floor(14));
    let mut upper = [0; VOLUME];
    let req = trip([2, 15, 0], [3, 15, 0]);
    assert_eq!(solve(&mut nav, req), Err(Failure::BlockedStart));
    nav.stage([0, 1, 0], 2, &upper).unwrap();
    nav.rebuild(1);
    let path = solve(&mut nav, req).unwrap();
    upper[3] = 7;
    nav.stage([0, 1, 0], 3, &upper).unwrap();
    assert!(!nav.is_current(&path));
    nav.rebuild(1);
    assert_eq!(solve(&mut nav, req), Err(Failure::BlockedGoal));
    let mut short = req;
    short.limits.height = 1;
    assert_eq!(solve(&mut nav, short).unwrap().cost, 1);
}

#[test]
fn stairs_respect_both_sweep_directions_and_material_policy() {
    let mut steps = [0; VOLUME];
    steps[1] = 1;
    steps[COLUMNS + 2] = 8;
    let mut nav = setup(&steps);
    let mut up = trip([1, 1, 0], [2, 2, 0]);
    let mut down = trip(up.goal, up.start);
    up.limits.entry_cost = |id| if id == 8 { 6 } else { 1 };
    up.limits.uphill_per_voxel = 3;
    assert_eq!(solve(&mut nav, up).unwrap().cost, 9);
    assert_eq!(solve(&mut nav, down).unwrap().cost, 1);
    up.limits.max_rise = 0;
    down.limits.max_drop = 0;
    assert_eq!(solve(&mut nav, up), Err(Failure::Unreachable));
    assert_eq!(solve(&mut nav, down), Err(Failure::Unreachable));
    up.limits.max_rise = 1;
    down.limits.max_drop = 1;
    up.limits.entry_cost = |id| u16::from(id != 8);
    assert_eq!(solve(&mut nav, up), Err(Failure::BlockedGoal));
    up.limits.entry_cost = |_| 1;
    steps[3 * COLUMNS + 1] = 1; // Fits at both endpoints, clips during the step.
    nav.stage(HOME, 2, &steps).unwrap();
    nav.rebuild(1);
    assert_eq!(solve(&mut nav, up), Err(Failure::Unreachable));
    assert_eq!(solve(&mut nav, down), Err(Failure::Unreachable));
}

#[test]
fn weighted_detour_is_optimal_and_cost_ceiling_inclusive() {
    let mut data = floor(0);
    data[2 * EDGE + 2] = 80;
    let mut nav = setup(&data);
    let mut req = trip([1, 1, 2], [3, 1, 2]);
    req.limits.entry_cost = |id| id;
    req.limits.max_cost = 4;
    let path = solve(&mut nav, req).unwrap();
    assert_eq!(path.cost, 4);
    assert_eq!(path.cells.len(), 5);
    assert!(!path.cells.contains(&[2, 1, 2]));
    assert_eq!(solve(&mut nav, req).unwrap(), path);
    req.limits.max_cost = 3;
    assert_eq!(solve(&mut nav, req), Err(Failure::CostLimit));
    req.goal = req.start;
    req.limits.max_cost = 0;
    req.limits.max_pops = 1;
    let zero = solve(&mut nav, req).unwrap();
    assert_eq!((zero.cells, zero.cost), (vec![req.start], 0));
}

#[test]
fn round_robin_capacity_retarget_and_pop_limit() {
    let mut nav = setup(&floor(0));
    let mut long = trip([2, 1, 2], [12, 1, 2]);
    long.limits.max_pops = 2;
    nav.submit(long).unwrap();
    let mut short = Request { id: 2, ..long };
    nav.submit(short).unwrap();
    assert_eq!(
        nav.submit(Request { id: 3, ..long }),
        Err(SubmitError::QueueFull)
    );
    short.goal = short.start;
    nav.submit(short).unwrap();
    short.limits.height = 0;
    assert_eq!(nav.submit(short), Err(SubmitError::InvalidLimits));
    assert!(nav.advance(0).is_empty());
    assert!(nav.advance(1).is_empty());
    let first = nav.advance(1).pop().unwrap();
    assert_eq!(
        (first.id, first.pops, first.outcome.unwrap().cost),
        (2, 1, 0)
    );
    let last = nav.advance(1).pop().unwrap();
    assert_eq!(last.outcome, Err(Failure::SearchLimit));
    assert_eq!(last.pops, 2);
    nav.submit(long).unwrap();
    assert!(nav.cancel(1));
    assert!(!nav.cancel(1));
    assert_eq!(nav.pending_paths(), 0);
}

#[test]
fn in_flight_search_restarts_on_local_edit_only_and_waits_for_rebuild() {
    let mut data = floor(0);
    let mut nav = setup(&data);
    nav.stage([4, 0, 0], 2, &data).unwrap();
    nav.rebuild(1);
    let local = trip([3, 1, 2], [6, 1, 2]);
    let far = Request {
        id: 2,
        ..trip([67, 1, 2], [70, 1, 2])
    };
    nav.submit(local).unwrap();
    nav.submit(far).unwrap();
    assert!(nav.advance(4).is_empty());
    data[2 * EDGE + 4] = 0;
    nav.stage(HOME, 3, &data).unwrap();
    let results = nav.advance(100);
    assert_eq!(results.len(), 1);
    assert_eq!((results[0].id, results[0].pops), (2, 4));
    assert_eq!(nav.pending_paths(), 1);
    nav.rebuild(1);
    let rerouted = nav.advance(100).pop().unwrap();
    assert_eq!(rerouted.outcome.unwrap().cost, 5);
    assert!(rerouted.pops >= 8);
}

#[test]
fn stale_gpu_results_cannot_replace_newer_or_unloaded_tiles() {
    let mut data = floor(0);
    let mut nav = DynamicNav::new(1, 1);
    nav.stage(HOME, 1, &data).unwrap();
    data[2] = 0;
    data[COLUMNS * 15 + 3] = u16::MAX;
    nav.stage(HOME, 2, &data).unwrap();
    assert!(!nav.finish_upload(HOME, 1, [0; COLUMNS]));
    assert!(!nav.finish_upload(HOME, 2, [1 << 16; COLUMNS]));
    let masks = *column_masks(&data);
    assert_eq!((masks[2], masks[3]), (0, 0x8001));
    assert!(nav.finish_upload(HOME, 2, masks));
    assert_eq!(nav.rebuild(1), 0);
    assert!(!nav.finish_upload(HOME, 2, [0; COLUMNS]));
    assert!(solve(&mut nav, trip([3, 1, 0], [4, 1, 0])).is_ok());
    nav.remove(HOME);
    assert!(!nav.finish_upload(HOME, 2, masks));
    nav.stage(HOME, 3, &data).unwrap();
    nav.rebuild(1);
    assert!(!nav.finish_upload(HOME, 3, masks));
}

#[test]
fn a_deferred_neighbour_counts_the_pop_but_sleeping_and_endpoint_checks_do_not() {
    let mut nav = setup(&floor(0));
    // Both endpoints are ready. Every route must cross the middle chunk.
    nav.stage([2, 0, 0], 2, &floor(0)).unwrap();
    nav.rebuild(1);
    let mut req = trip([15, 1, 2], [32, 1, 2]);
    req.limits.max_pops = 18;
    nav.stage([1, 0, 0], 3, &floor(0)).unwrap();
    nav.submit(req).unwrap();
    assert!(nav.advance(32).is_empty());
    assert!(nav.advance(32).is_empty());
    nav.rebuild(1);
    let exhausted = nav.advance(32).pop().unwrap();
    assert_eq!(exhausted.pops, 18);
    assert_eq!(exhausted.outcome, Err(Failure::SearchLimit));
    assert_eq!(solve(&mut nav, req).unwrap().cost, 17);

    req.start[1] = 0;
    nav.submit(req).unwrap();
    let blocked = nav.advance(1).pop().unwrap();
    assert_eq!(blocked.pops, 0);
    assert_eq!(blocked.outcome, Err(Failure::BlockedStart));
}

#[test]
fn extreme_signed_coordinates_do_not_wrap() {
    let mut nav = DynamicNav::new(2, 1);
    for (version, x) in [(1, i32::MIN), (2, i32::MAX)] {
        nav.stage([x.div_euclid(16), 0, 0], version, &floor(0))
            .unwrap();
    }
    nav.rebuild(2);
    let mut req = trip([i32::MIN, 1, 0], [i32::MAX, 1, 0]);
    req.limits.max_cost = 3;
    assert_eq!(solve(&mut nav, req), Err(Failure::CostLimit));
    req.goal[0] = i32::MIN + 1;
    assert_eq!(solve(&mut nav, req).unwrap().cost, 1);
    req.start[1] = i32::MIN;
    assert_eq!(solve(&mut nav, req), Err(Failure::BlockedStart));
}
