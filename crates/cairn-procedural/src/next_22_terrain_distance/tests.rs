use super::*;
use std::collections::BTreeSet;

fn view(x: i32, z: i32, editable_radius: u8, radius: u16) -> View {
    View {
        focus: [x, 1, z],
        editable_radius,
        radius,
        anchor: [x * EDGE, 16, z * EDGE],
    }
}

fn full(stream: &mut TerrainDistance, rt: &TerrainRuntime, v: View) -> Frame {
    let frame = stream.tick(rt, v, usize::MAX, |_| true).unwrap();
    assert_eq!(
        (frame.pending, frame.overflow, frame.fallback_draws),
        (0, 0, 0)
    );
    frame
}

// Check both the resulting ownership mask and the actual coordinates sent to the shader.
fn check_cover(stream: &TerrainDistance, rt: &TerrainRuntime, v: View, frame: &Frame) {
    let [x, _, z] = v.focus;
    let r = i32::from(v.radius);
    let mut expected = BTreeSet::new();
    for cx in (x - r).max(MIN_CHUNK)..=(x + r).min(MAX_CHUNK) {
        for cz in (z - r).max(MIN_CHUNK)..=(z + r).min(MAX_CHUNK) {
            if x.abs_diff(cx).max(z.abs_diff(cz)) > u32::from(v.editable_radius) {
                expected.insert([cx, cz]);
            }
        }
    }
    for c in rt.chunks() {
        expected.remove(&[c.coord[0], c.coord[2]]);
    }
    let slots: BTreeMap<_, _> = stream.resident().map(|u| (u.slot, u.tile)).collect();
    assert_eq!(slots.len(), stream.resident().len());
    for draw in &frame.draws {
        assert_eq!(slots.get(&draw.slot), Some(&draw.source));
        let [source, clip] = draw.instance(v.anchor);
        assert_eq!(source[3], f32::from(draw.slot));
        for i in 0..2 {
            let a = v.anchor[i * 2];
            assert!(0.0 <= clip[i] && clip[i] < clip[i + 2] && clip[i + 2] <= 8.0);
            assert_eq!(source[i] + clip[i] * source[2], relative(draw.min[i], a));
            assert_eq!(
                source[i] + clip[i + 2] * source[2],
                relative(draw.max[i], a)
            );
        }
        for cx in draw.min[0]..draw.max[0] {
            for cz in draw.min[1]..draw.max[1] {
                assert!(
                    expected.remove(&[cx, cz]),
                    "duplicate or excluded [{cx}, {cz}]"
                );
            }
        }
    }
    assert!(expected.is_empty(), "missing columns: {}", expected.len());
}

#[test]
fn hierarchical_cover_is_exact_and_stable_in_negative_space() {
    let rt = TerrainRuntime::new(42);
    let mut stream = TerrainDistance::new(2048);
    let mut v = view(-1000003, -97, 3, 64);
    let frame = full(&mut stream, &rt, v);
    check_cover(&stream, &rt, v, &frame);
    assert!(frame.draws.len() < 1000);
    assert!(frame.draws.iter().any(|d| d.source.level() >= 3));
    assert!(frame.draws.iter().any(|d| d.source.level() == 0));
    assert_eq!(frame.uploads.len(), frame.draws.len());
    assert_eq!(rt.world().resident_len(), 0);
    assert_eq!(VERTICES, 576);
    for u in frame.uploads {
        let [x, z] = u.tile.origin();
        let span = u.tile.span();
        assert_eq!([x.rem_euclid(span), z.rem_euclid(span)], [0, 0]);
        assert_eq!(u.byte_offset(), 324 * u64::from(u.slot));
        for (i, &h) in u.heights.iter().enumerate() {
            let dx = (i % 9) as i32 * span * 2;
            let dz = (i / 9) as i32 * span * 2;
            assert_eq!(h, surface_height(42, x * EDGE + dx, z * EDGE + dz) + 1);
        }
    }
    v.anchor[0] -= 13;
    let warm = stream.tick(&rt, v, 0, |_| true).unwrap();
    assert!(warm.uploads.is_empty());
    assert_eq!(warm.draws, frame.draws);
    check_cover(&stream, &rt, v, &warm);
}

#[test]
fn zero_budget_clips_cached_parent_around_lingering_editable_column() {
    let mut rt = TerrainRuntime::new(7);
    let mut stream = TerrainDistance::new(1024);
    let v = view(0, 0, 2, 32);
    let initial = full(&mut stream, &rt, v);
    let old = [18, 1, 9];
    assert!(rt.set_voxel([18 * EDGE, 24, 9 * EDGE], 91));
    rt.tick(old, 0, 0, 1, 1).unwrap();
    rt.tick(v.focus, v.editable_radius, 0, 0, 0).unwrap();
    assert!(rt.chunk(old).is_some());
    let transition = stream.tick(&rt, v, 0, |_| true).unwrap();
    assert!(transition.uploads.is_empty());
    assert!(transition.pending > 0 && transition.fallback_draws > 0);
    check_cover(&stream, &rt, v, &transition);
    let snapshot = rt.snapshot();
    let split = full(&mut stream, &rt, v);
    check_cover(&stream, &rt, v, &split);
    assert_eq!(rt.snapshot(), snapshot);
    rt.tick(v.focus, v.editable_radius, 0, 100, 0).unwrap();
    assert!(rt.chunk(old).is_none());
    let back = stream.tick(&rt, v, 0, |_| true).unwrap();
    assert_eq!(initial.draws, back.draws);
    check_cover(&stream, &rt, v, &back);
}

#[test]
fn nearest_first_with_deterministic_ties_and_no_overflow_churn() {
    let rt = TerrainRuntime::new(13);
    let v = view(0, 0, 0, 10);
    let mut stream = TerrainDistance::new(4);
    let expected = [[-1, 0], [0, -1], [0, 1], [1, 0]];
    for (i, p) in expected.into_iter().enumerate() {
        let frame = stream.tick(&rt, v, 1, |_| true).unwrap();
        assert_eq!(frame.uploads.len(), 1);
        assert_eq!(frame.uploads[0].tile.origin(), p);
        assert_eq!(frame.pending, 3 - i);
        assert!(frame.overflow > 0);
    }
    let stable = stream.tick(&rt, v, 50, |_| true).unwrap();
    assert_eq!(stable.draws.len(), 4);
    assert!(stable.uploads.is_empty());
    let teleported = stream
        .tick(&rt, view(300, -127, 0, 10), 1, |_| true)
        .unwrap();
    assert_eq!(teleported.draws.len(), 1);
    assert_eq!(teleported.draws[0].min, [299, -127]);
    assert_eq!(stream.resident().len(), 4);
}

#[test]
fn changing_visibility_reuses_hot_slots_and_evicts_the_lru() {
    let rt = TerrainRuntime::new(1);
    let v = view(0, 0, 0, 3);
    let mut stream = TerrainDistance::new(2);
    let mut look = |x: i32| {
        let px = (x * EDGE + 1) as f32;
        let frame = stream
            .tick(&rt, v, 1, |b| {
                b.min[0] <= px && b.max[0] > px && b.min[2] <= 1. && b.max[2] > 1.
            })
            .unwrap();
        assert_eq!(frame.draws.len(), 1);
        assert_eq!(frame.draws[0].min, [x, 0]);
        (frame.draws[0].slot, frame.uploads.len())
    };
    assert_eq!(look(-1), (0, 1));
    assert_eq!(look(1), (1, 1));
    assert_eq!(look(-1), (0, 0));
    assert_eq!(look(2), (1, 1));
    assert_eq!(look(-1), (0, 0));
    assert_eq!(look(1), (1, 1));
    let cold = stream
        .tick(&TerrainRuntime::new(2), v, 0, |_| true)
        .unwrap();
    assert_eq!(stream.resident().len(), 0);
    assert!(cold.draws.is_empty());
    assert_eq!(cold.pending, 2);
}

#[test]
fn coarsening_reuses_children_without_overdrawing_the_new_near_window() {
    let rt = TerrainRuntime::new(4);
    let mut stream = TerrainDistance::new(1024);
    full(&mut stream, &rt, view(0, 0, 0, 32));
    let v = view(1, 0, 0, 31);
    let f = stream.tick(&rt, v, 0, |_| true).unwrap();
    assert!(f.fallback_draws > 0);
    let mut seen = BTreeSet::new();
    for d in &f.draws {
        for x in d.min[0]..d.max[0] {
            for z in d.min[1]..d.max[1] {
                assert_ne!([x, z], [1, 0]);
                assert!(seen.insert([x, z]));
            }
        }
    }
    let exact = full(&mut stream, &rt, v);
    check_cover(&stream, &rt, v, &exact);
}

#[test]
fn world_edges_maximum_radius_and_root_pruning_are_bounded() {
    let rt = TerrainRuntime::new(99);
    let mut stream = TerrainDistance::new(4096);
    for v in [
        view(MAX_CHUNK, MIN_CHUNK, 1, 24),
        view(MIN_CHUNK, MAX_CHUNK, 8, 25),
    ] {
        let f = full(&mut stream, &rt, v);
        check_cover(&stream, &rt, v, &f);
    }
    let v = view(-5, 3, 8, u16::MAX);
    let mut calls = 0;
    let hidden = stream
        .tick(&rt, v, 100, |_| {
            calls += 1;
            false
        })
        .unwrap();
    assert!((1..=25).contains(&calls));
    assert!(hidden.draws.is_empty() && hidden.uploads.is_empty());
    let huge = full(&mut stream, &rt, v);
    assert!(huge.draws.len() < 2000);
    let covered: i64 = huge
        .draws
        .iter()
        .map(|d| i64::from(d.max[0] - d.min[0]) * i64::from(d.max[1] - d.min[1]))
        .sum();
    assert_eq!(covered, 131071_i64.pow(2) - 17_i64.pow(2));
}

#[test]
fn disabled_and_invalid_views_do_not_issue_work() {
    let rt = TerrainRuntime::new(7);
    let mut stream = TerrainDistance::new(0);
    let mut v = view(1, 2, 2, 5);
    let limited = stream.tick(&rt, v, 10, |_| true).unwrap();
    assert!(limited.overflow > 0 && limited.draws.is_empty());
    v.radius = 2;
    let off = stream.tick(&rt, v, 10, |_| unreachable!()).unwrap();
    assert_eq!(off.overflow, 0);
    v.editable_radius = MAX_HORIZONTAL_RADIUS + 1;
    assert!(matches!(
        stream.tick(&rt, v, 0, |_| true),
        Err(WorldError::InvalidRadius)
    ));
    v.editable_radius = 1;
    v.focus[0] = MAX_CHUNK + 1;
    assert!(matches!(
        stream.tick(&rt, v, 0, |_| true),
        Err(WorldError::InvalidFocus)
    ));
}
