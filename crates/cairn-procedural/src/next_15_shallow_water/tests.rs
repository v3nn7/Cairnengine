use super::*;

fn run(grid: &mut ShallowWater, seconds: f64) {
    let before = grid.volume_m3();
    let report = grid.advance(seconds, 5000).unwrap();
    assert_eq!(report.remaining_seconds, 0.0);
    for c in grid.cells() {
        assert!(c.depth.is_finite() && c.depth >= 0.0);
        assert!(c.discharge.iter().all(|q| q.is_finite()));
        assert!(!c.solid || (c.depth == 0.0 && c.discharge == [0.0; 2]));
    }
    let error = (grid.volume_m3() - before).abs();
    assert!(error <= 1.0e-11 * before.max(1.0), "volume drift {error:e}");
}

#[test]
fn digging_a_channel_routes_water_into_a_previously_dry_pit() {
    // High dry bank separates the west pond from a rectangular excavation.
    let mut grid = ShallowWater::new(17, 9, 0.5, &[1.5; 17 * 9]).unwrap();
    for z in 0..9 {
        for x in 0..7 {
            grid.set_bed(x, z, 0.0).unwrap();
            grid.set_water(x, z, 0.8, [0.0; 2]).unwrap();
        }
    }
    for z in 3..6 {
        for x in 11..16 {
            grid.set_bed(x, z, -0.75).unwrap();
        }
    }
    let pit = |grid: &ShallowWater| {
        grid.cells()
            .iter()
            .filter(|c| c.bed == -0.75)
            .map(|c| c.depth * 0.25)
            .sum::<f64>()
    };
    let initial = grid.volume_m3();
    run(&mut grid, 2.0);
    assert_eq!(pit(&grid), 0.0);

    for x in 7..11 {
        grid.set_bed(x, 4, -0.25).unwrap();
    }
    assert_eq!(grid.volume_m3(), initial);
    assert_eq!(pit(&grid), 0.0);
    run(&mut grid, 0.25);
    let entrance = grid.cell(7, 4).unwrap();
    assert!(entrance.depth > 0.0 && entrance.velocity()[0] > 0.0);
    run(&mut grid, 5.75);
    let received = pit(&grid);
    assert!(received > 1.0);
    assert!(grid.cell(15, 4).unwrap().depth > 0.05);
    assert!(grid.cell(2, 4).unwrap().depth < 0.8);
    assert!(grid.cells().iter().all(|c| c.bed < 1.5 || c.depth == 0.0));
    println!(
        "pit after 6 s = {received:.8} m3, total {initial:.10} -> {:.10} m3",
        grid.volume_m3()
    );
}

#[test]
fn deepening_a_wet_cell_preserves_inventory_and_levels_the_surface() {
    let mut grid = ShallowWater::new(7, 7, 0.5, &[0.0; 49]).unwrap();
    for z in 0..7 {
        for x in 0..7 {
            grid.set_water(x, z, 1.0, [0.0; 2]).unwrap();
        }
    }
    grid.set_bed(3, 3, -0.75).unwrap();
    assert_eq!(grid.volume_m3(), 12.25);
    assert_eq!(grid.cell(3, 3).unwrap().surface_y(), Some(0.25));
    run(&mut grid, 0.2);
    assert!(grid.cell(3, 3).unwrap().depth > 1.25);
    run(&mut grid, 10.0);
    let level = 1.0 - 0.75 / 49.0;
    for c in grid.cells() {
        assert!((c.surface_y().unwrap() - level).abs() < 1.0e-4);
    }
}

#[test]
fn a_lake_at_rest_stays_at_rest_across_steps_shorelines_and_piers() {
    let bed = [
        -1.0, 0.0, 0.5, 1.25, 0.0, 0.75, 2.0, 1.0, 0.25, 0.0, 0.5, 1.0,
    ];
    let mut grid = ShallowWater::new(4, 3, 1.0, &bed).unwrap();
    for (i, &b) in bed.iter().enumerate() {
        grid.set_water(i % 4, i / 4, (1.0 - b).max(0.0), [0.0; 2])
            .unwrap();
    }
    grid.set_solid(2, 1, true).unwrap();
    let old = grid.cells().to_vec();
    run(&mut grid, 6.0);
    assert_eq!(old, grid.cells());
}

#[test]
fn an_impermeable_wall_only_passes_water_through_an_open_gate() {
    let mut grid = ShallowWater::new(15, 9, 0.75, &[0.0; 135]).unwrap();
    for z in 0..9 {
        grid.set_solid(6, z, true).unwrap();
        for x in 0..6 {
            grid.set_water(x, z, 1.0, [1.0, 0.0]).unwrap();
        }
    }
    run(&mut grid, 3.0);
    assert!(
        grid.cells()
            .iter()
            .enumerate()
            .all(|(i, c)| i % 15 < 6 || c.depth == 0.0)
    );
    grid.set_solid(6, 2, false).unwrap();
    run(&mut grid, 4.0);
    // A narrow off-centre gate sends a jet straight ahead before it spreads sideways.
    let downstream: f64 = grid
        .cells()
        .chunks(15)
        .flat_map(|row| &row[7..])
        .map(|c| c.depth * 0.75 * 0.75)
        .sum();
    assert!(downstream > 3.0);
    assert!(grid.cell(7, 2).unwrap().depth > 0.1);
    run(&mut grid, 4.0);
    assert!(grid.cell(10, 6).unwrap().depth > 0.05);
    assert!(grid.cell(6, 3).unwrap().surface_y().is_none());
}

#[test]
fn closing_a_wet_cell_displaces_mass_or_refuses_atomically() {
    let mut grid = ShallowWater::new(3, 1, 2.0, &[0.0; 3]).unwrap();
    grid.set_water(1, 0, 1.0, [1.0, 2.0]).unwrap();
    grid.set_solid(1, 0, true).unwrap();
    assert_eq!(grid.volume_m3(), 4.0);
    assert_eq!(grid.cell(0, 0).unwrap().depth, 0.5);
    assert_eq!(grid.cell(2, 0).unwrap().depth, 0.5);
    assert_eq!(
        grid.set_solid(0, 0, true),
        Err(WaterError::NoDisplacementPath)
    );
    assert_eq!(
        grid.set_water(1, 0, 3.0, [0.0; 2]),
        Err(WaterError::SolidCell)
    );
    assert!(!grid.cell(0, 0).unwrap().solid);
    assert_eq!(grid.volume_m3(), 4.0);
    run(&mut grid, 1.0);
}

#[test]
fn the_cfl_budget_returns_time_and_never_discards_thin_films() {
    let mut grid = ShallowWater::new(2, 1, 0.05, &[0.0; 2]).unwrap();
    assert_eq!(grid.advance(10.0, 1).unwrap().substeps, 0);
    grid.set_water(0, 0, 2.0, [35.0, 0.0]).unwrap();
    let limit = grid.stable_dt();
    assert!(limit > 0.0 && limit < 0.001);
    assert_eq!(grid.advance(1.0, 0).unwrap().remaining_seconds, 1.0);
    let report = grid.advance(1.0, 1).unwrap();
    assert_eq!(report.substeps, 1);
    assert_eq!(report.remaining_seconds, 1.0 - limit);
    assert!(grid.cells().iter().all(|c| c.depth > 0.0));
    run(&mut grid, report.remaining_seconds);
    assert!((grid.volume_m3() - 2.0 * grid.size * grid.size).abs() < 1.0e-14);

    grid.set_water(0, 0, 1.0e-8, [0.0; 2]).unwrap();
    grid.set_water(1, 0, 0.0, [0.0; 2]).unwrap();
    let before = grid.volume_m3();
    run(&mut grid, 1.0);
    assert!((before - grid.volume_m3()).abs() < 1.0e-24);
}

#[test]
fn irregular_terrain_stays_finite_and_conservative_under_repeated_edits() {
    let mut grid = ShallowWater::new(19, 13, 0.25, &[0.0; 247]).unwrap();
    for i in 0..247 {
        let (x, z) = (i % 19, i / 19);
        grid.set_bed(x, z, (i * 17 % 23) as f32 * 0.05 - 0.5)
            .unwrap();
        if i % 11 == 0 {
            grid.set_solid(x, z, true).unwrap();
        } else if i % 3 == 0 {
            grid.set_water(x, z, (i % 7) as f32 * 0.25, [2.0, -0.75])
                .unwrap();
        }
    }
    let v0 = grid.volume_m3();
    for i in 0..50 {
        grid.set_bed((i * 5) % 19, (i * 7) % 13, -1.0).unwrap();
        run(&mut grid, 0.1);
    }
    let drift = (grid.volume_m3() - v0).abs();
    println!("irregular grid absolute volume error = {drift:e} m3");
    assert!(drift < 1.0e-11);
}

#[test]
fn a_high_dry_rim_reflects_a_current_until_the_pond_overtops_it() {
    let mut grid = ShallowWater::new(3, 3, 1.0, &[2.0; 9]).unwrap();
    grid.set_bed(1, 1, 0.0).unwrap();
    grid.set_water(1, 1, 1.0, [0.75, -0.25]).unwrap();
    run(&mut grid, 1.0);
    let c = grid.cell(1, 1).unwrap();
    assert_eq!(c.depth, 1.0);
    assert!(c.velocity().iter().all(|u| u.abs() < 0.005));
    grid.set_water(1, 1, 2.5, [0.0; 2]).unwrap();
    run(&mut grid, 0.1);
    assert!(grid.cell(1, 0).unwrap().depth > 0.0);
}

#[test]
fn equal_depth_current_transports_mass_along_z() {
    let mut grid = ShallowWater::new(1, 3, 1.0, &[0.0; 3]).unwrap();
    for z in 0..3 {
        grid.set_water(0, z, 1.0, [0.0, 0.0]).unwrap();
    }
    grid.set_water(0, 1, 1.0, [0.0, 1.0]).unwrap();
    run(&mut grid, 0.01);
    // At equal depth the Rusanov mass flux on both internal faces is h*u/2.
    assert!((grid.cell(0, 0).unwrap().depth - 0.995).abs() < 1.0e-12);
    assert!((grid.cell(0, 2).unwrap().depth - 1.005).abs() < 1.0e-12);
}

#[test]
fn coordinates_and_invalid_values_are_checked_before_mutation() {
    assert!(ShallowWater::new(usize::MAX, 2, 1.0, &[]).is_err());
    assert!(ShallowWater::new(1, 1, 0.0, &[0.0]).is_err());
    assert!(ShallowWater::new(2, 2, 1.0, &[0.0; 3]).is_err());
    assert!(ShallowWater::new(1, 1, 1.0, &[f32::NAN]).is_err());
    let mut grid = ShallowWater::new(1, 1, 2.0, &[0.0]).unwrap();
    grid.set_water(0, 0, 1.0, [0.0; 2]).unwrap();
    assert!(grid.cell(usize::MAX, 1).is_none());
    assert!(grid.set_water(0, 0, -1.0, [0.0; 2]).is_err());
    assert!(grid.set_water(0, 0, 0.0, [f32::NAN; 2]).is_err());
    assert!(grid.set_bed(0, 0, f32::INFINITY).is_err());
    assert!(grid.set_solid(0, 1, true).is_err());
    assert!(grid.advance(f64::NAN, 1).is_err());
    assert!(grid.advance(-1.0, 1).is_err());
    assert_eq!(grid.volume_m3(), 4.0);
}

#[test]
fn gpu_state_is_row_major_with_an_explicit_wall_marker() {
    let mut grid = ShallowWater::new(2, 2, 0.5, &[0.0, 1.0, 2.0, 3.0]).unwrap();
    grid.set_water(0, 1, 0.25, [-2.0, 4.0]).unwrap();
    grid.set_solid(1, 0, true).unwrap();
    assert_eq!(grid.cells()[2].gpu_state(), [0.25, -0.5, 1.0, 2.0]);
    assert_eq!(grid.cells()[1].gpu_state(), [-1.0, 0.0, 0.0, 1.0]);
}
