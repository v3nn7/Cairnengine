use super::*;

fn distance(v: i32, period: i32) -> i32 {
    let r = v.rem_euclid(period);
    r.min(period - r)
}

// Sinks every 64 X and 8 Z. Each row drops to z=0 before flowing
// along X. One stream crosses x=0 heading west to the sink at -20.
fn valley([x, z]: Xz) -> i32 {
    distance(x.wrapping_add(20), 64) + 4 * distance(z, 8)
}

fn valley_worker() -> Hydrology {
    Hydrology::from_bed(
        valley,
        Settings {
            stream_min_cells: NonZeroU32::new(16).unwrap(),
            ..Settings::default()
        },
    )
}

#[test]
fn closed_basin_fills_to_its_lowest_saddle_and_counts_each_column_once() {
    let mut worker = Hydrology::from_bed(
        |[x, z]| distance(x, 16).pow(2) + distance(z, 16).pow(2) - 70,
        Settings::default(),
    );
    let sink = worker.sample([0, 0]).unwrap();
    assert_eq!(sink.downstream, None);
    assert_eq!(sink.contributing_cells, 16 * 16);
    assert_eq!(sink.water, Water::Lake { level_y: -6 });
    assert_eq!(sink.depth(), 64.0);
    let bank = worker.sample([3, 4]).unwrap();
    assert_eq!(bank.basin, [0, 0]);
    assert_eq!(bank.depth(), 39.0);
    assert_eq!(bank.surface_y(-10), 4.0);
    assert_eq!(worker.sample([8, 0]).unwrap().depth(), 0.0);
    assert_eq!(worker.sample([9, 0]).unwrap().basin, [16, 0]);
}

#[test]
fn equal_height_outlets_use_world_ties_even_when_queried_in_reverse() {
    let make = || {
        Hydrology::from_bed(
            |[x, z]| distance(x, 8).min(2) + 4 * distance(z, 8),
            Settings::default(),
        )
    };
    let mut a = make();
    let mut b = make();
    let mid = a.sample([4, 0]).unwrap();
    assert_eq!(mid.downstream, Some([3, 0]));
    assert_eq!(mid.basin, [0, 0]);
    assert_eq!(b.sample([5, 0]).unwrap().basin, [8, 0]);
    assert_eq!(mid, b.sample([4, 0]).unwrap());
    for x in -8..=8 {
        assert_eq!(a.sample([x, 0]), b.sample([x, 0]));
    }
}

#[test]
fn flat_sink_has_one_terminal_and_no_cycles() {
    let mut h = Hydrology::from_bed(
        |[x, z]| (distance(x, 8) - 1).max(0) + (distance(z, 8) - 1).max(0),
        Settings::default(),
    );
    for z in -1..=1 {
        for x in -1..=1 {
            let c = h.sample([x, z]).unwrap();
            assert_eq!(c.basin, [-1, -1]);
            assert_eq!(c.downstream.is_none(), [x, z] == c.basin);
            assert_eq!(c.water, Water::Lake { level_y: 3 });
            if let Some(d) = c.downstream {
                assert!(h.sample(d).unwrap().contributing_cells > c.contributing_cells);
            }
        }
    }
}

#[test]
fn river_crosses_signed_seam_and_reaches_the_lake() {
    let mut worker = valley_worker();
    let source = worker.sample([0, 0]).unwrap();
    assert_eq!(source.downstream, Some([-1, 0]));
    assert_eq!(source.basin, [-20, 0]);
    assert_eq!(source.contributing_cells, 13 * 8);
    assert_eq!(source.water, Water::Stream { depth_256: 112 });
    let mut p = [0, 0];
    for _ in 0..20 {
        let current = worker.sample(p).unwrap();
        p = current.downstream.unwrap();
        let below = worker.sample(p).unwrap();
        assert!(below.contributing_cells > current.contributing_cells);
        assert!(below.surface_y(0) <= current.surface_y(0));
        assert!(below.depth() > 0.0);
        assert_eq!(below.basin, source.basin);
    }
    assert_eq!(p, source.basin);
    assert_eq!(worker.sample(p).unwrap().water, Water::Lake { level_y: 16 });
    assert_eq!(worker.sample(p).unwrap().contributing_cells, 64 * 8);
}

#[test]
fn independent_tiles_share_both_halo_rows_and_gpu_values() {
    let a = valley_worker().chunk([-1, -1]).unwrap();
    let east = valley_worker().chunk([0, -1]).unwrap();
    let south = valley_worker().chunk([-1, 0]).unwrap();
    let southeast = valley_worker().chunk([0, 0]).unwrap();
    let edge = CHUNK_SIZE as i32;
    assert_eq!(a.origin(), [-edge, -edge]);
    assert!(a.get([-2, 0]).is_none());
    assert!(a.get([0, edge + 1]).is_none());
    let texels = a.texels(16);
    let east_texels = east.texels(16);
    let south_texels = south.texels(16);
    let index = |x: i32, z: i32| ((z + 1) as usize * TILE_EDGE) + (x + 1) as usize;
    assert_eq!(texels.len(), TILE_EDGE * TILE_EDGE);
    for j in -1..=edge {
        for i in -1..=0 {
            assert_eq!(a.get([edge + i, j]), east.get([i, j]));
            assert_eq!(a.get([j, edge + i]), south.get([j, i]));
            assert_eq!(texels[index(edge + i, j)], east_texels[index(i, j)]);
            assert_eq!(texels[index(j, edge + i)], south_texels[index(j, i)]);
        }
    }
    assert_eq!(a.get([edge, edge]), southeast.get([0, 0]));
    assert_eq!(texels[index(edge, edge)], [4.4375, 0.4375, -1.0, 0.0]);
    assert_eq!(texels[index(1, edge)], [0.0, 11.0, 0.0, 0.0]);
    assert_eq!(texels[index(edge, edge - 1)][1..], [0.0, 0.0, 0.0]);
}

#[test]
fn generated_world_matches_face_heights_and_flow_conservation_across_chunks() {
    let seed = 42;
    let mut a = Hydrology::new(seed, Settings::default());
    let mut b = Hydrology::new(seed, Settings::default());
    let west = a.chunk([-1, 0]).unwrap();
    let east = b.chunk([0, 0]).unwrap();
    assert_eq!(a.chunk([0, 0]).unwrap(), east);
    assert_eq!(b.chunk([-1, 0]).unwrap(), west);
    a.clear();
    assert_eq!(a.chunk([-1, 0]).unwrap(), west);
    assert_ne!(
        Hydrology::new(seed + 1, Settings::default())
            .chunk([-1, 0])
            .unwrap(),
        west
    );
    for z in 0..CHUNK_SIZE as i32 {
        assert_eq!(west.get([CHUNK_SIZE as i32, z]), east.get([0, z]));
        for x in 0..CHUNK_SIZE as i32 {
            let c = *east.get([x, z]).unwrap();
            assert_eq!(c.bed_y, surface_height(seed, x, z) + 1);
            assert_eq!(c.surface_y(0) - c.bed_y as f32, c.depth());
            let mut total = 1;
            for q in [[x - 1, z], [x + 1, z], [x, z - 1], [x, z + 1]] {
                let neighbor = east.get(q).unwrap();
                if neighbor.downstream == Some([x, z]) {
                    total += neighbor.contributing_cells;
                    assert_eq!(c.basin, neighbor.basin);
                    assert!(c.bed_y <= neighbor.bed_y);
                    if neighbor.depth() > 0.0 {
                        assert!(c.depth() > 0.0);
                        assert!(c.surface_y(0) <= neighbor.surface_y(0));
                    }
                }
            }
            assert_eq!(total, c.contributing_cells);
        }
    }
}

#[test]
fn revision_one_reproduces_a_generated_crossing_and_a_deep_lake() {
    let mut h = Hydrology::new(42, Settings::default());
    assert_eq!(HYDROLOGY_VERSION, 1);
    let stream = h.sample([0, -86]).unwrap();
    assert_eq!(stream.bed_y, 11);
    assert_eq!(stream.downstream, Some([-1, -86]));
    assert_eq!(stream.basin, [-17, -78]);
    assert_eq!(stream.contributing_cells, 380);
    assert_eq!(stream.water, Water::Stream { depth_256: 112 });
    let lake = h.sample([126, -96]).unwrap();
    assert_eq!(lake.basin, [125, -91]);
    assert_eq!(lake.contributing_cells, 1340);
    assert_eq!(lake.water, Water::Lake { level_y: -1 });
    assert_eq!(lake.depth(), 8.0);
}

#[test]
fn world_ends_clip_only_halos_and_invalid_chunk_indices_are_rejected() {
    let mut worker = Hydrology::from_bed(
        |[x, z]| distance(x, 8) + distance(z, 8),
        Settings::default(),
    );
    let edge = CHUNK_SIZE as i32;
    let coord = [i32::MIN / edge, i32::MAX / edge];
    let tile = worker.chunk(coord).unwrap();
    assert_eq!(tile.origin(), [i32::MIN, i32::MAX - edge + 1]);
    assert_eq!(tile.get([-1, 0]), tile.get([0, 0]));
    assert_eq!(tile.get([0, edge]), tile.get([0, edge - 1]));
    for p in [[coord[0] - 1, 0], [0, coord[1] + 1]] {
        assert_eq!(worker.chunk(p), Err(HydroError::InvalidChunk(p)));
    }
}

#[test]
fn bounded_search_never_publishes_partial_results_and_reuses_evicted_workers() {
    let settings = Settings {
        max_columns: NonZeroU32::new(128).unwrap(),
        ..Settings::default()
    };
    let bed = |[x, z]: Xz| {
        if x < 0 {
            0
        } else {
            distance(x, 4) + distance(z, 4)
        }
    };
    let mut worker = Hydrology::from_bed(bed, settings);
    let expected = worker.sample([40, 0]).unwrap();
    assert_eq!(
        worker.sample([-500, 0]),
        Err(HydroError::CatchmentTooLarge { max_columns: 128 })
    );
    assert!(worker.nodes.is_empty());
    for x in (40..100).step_by(4) {
        assert_eq!(worker.sample([x, 0]).unwrap().contributing_cells, 16);
        assert!(worker.nodes.len() <= 128);
    }
    assert_eq!(worker.sample([40, 0]).unwrap(), expected);
}
