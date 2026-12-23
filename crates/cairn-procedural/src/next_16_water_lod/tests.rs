use super::*;
use crate::next_15_shallow_water::ShallowWater;
use Step::{Coarsen, Hold, Refine};

fn column(bed: f32, depth: f64) -> Cell {
    Cell {
        bed,
        depth,
        ..Cell::default()
    }
}

fn close(a: f64, b: f64) {
    let error = (a - b).abs();
    assert!(
        error <= 2.0e-13 * a.abs().max(b.abs()).max(1.0),
        "{a} != {b}"
    );
}

fn integrated_q(grid: &WaterLod) -> [f64; 2] {
    let area = f64::from(grid.dimensions().2).powi(2);
    std::array::from_fn(|axis| grid.cells().iter().map(|c| c.discharge[axis]).sum::<f64>() * area)
}

#[test]
fn multilevel_roundtrip_on_512_restores_every_fine_cell() {
    let initial: Vec<_> = (0..512 * 512)
        .map(|i| {
            let h = f64::from(i % 23) / 37.0;
            Cell {
                bed: (i % 17) as f32 * 0.125 - 4.0,
                depth: h,
                discharge: [h * 1.75, -h * 0.25],
                solid: false,
            }
        })
        .collect();
    let mut grid = WaterLod::new(512, 512, 0.25, initial.clone()).unwrap();
    let volume = grid.volume_m3();
    for level in 1..=9 {
        grid.transition(Coarsen).unwrap();
        assert_eq!(
            grid.dimensions(),
            (512 >> level, 512 >> level, 0.25 * (1 << level) as f32)
        );
        close(grid.volume_m3(), volume);
    }
    assert_eq!(grid.transition(Coarsen), Err(LodError::UnalignedExtent));
    for _ in 0..9 {
        grid.transition(Refine).unwrap();
        close(grid.volume_m3(), volume);
    }
    assert_eq!(grid.cells(), initial);
    assert_eq!(grid.volume_m3(), volume);
    assert_eq!(grid.transition(Refine), Err(LodError::AlreadyFinest));
}

#[test]
fn shore_levels_and_discharge_follow_the_changed_parent() {
    let mut grid = WaterLod::new(
        2,
        2,
        0.5,
        vec![
            column(-1.0, 2.0),
            column(0.0, 1.0),
            column(1.25, 0.0),
            column(4.0, 0.0),
        ],
    )
    .unwrap();
    grid.transition(Coarsen).unwrap();
    assert_eq!(grid.cells()[0].surface_y(), Some(1.0));
    let changed = Cell {
        depth: 1.25,
        discharge: [1.5, -0.5],
        ..grid.cells()[0]
    };
    grid.sync(&[changed]).unwrap();
    grid.transition(Refine).unwrap();
    let h: Vec<_> = grid.cells().iter().map(|c| c.depth).collect();
    assert_eq!(h, [2.75, 1.75, 0.5, 0.0]);
    close(grid.volume_m3(), 1.25);
    let [qx, qz] = integrated_q(&grid);
    close(qx, 1.5);
    close(qz, -0.5);
    assert_eq!(grid.cells()[3].discharge, [0.0; 2]);
    for c in &grid.cells()[..3] {
        close(c.velocity()[0], 1.2);
        close(c.velocity()[1], -0.4);
    }
}

#[test]
fn dry_basin_wets_from_lowest_bed_and_drains_without_negative_films() {
    let mut grid = WaterLod::new(
        2,
        2,
        1.0,
        vec![
            column(12.0, 0.0),
            column(-5.0, 0.0),
            column(1.0, 0.0),
            column(-4.0, 0.0),
        ],
    )
    .unwrap();
    for (h, expected) in [
        (1.0, [0.0, 2.5, 0.0, 1.5]),
        (0.125, [0.0, 0.5, 0.0, 0.0]),
        (0.0, [0.0; 4]),
    ] {
        grid.transition(Coarsen).unwrap();
        grid.sync(&[Cell {
            depth: h,
            ..grid.cells()[0]
        }])
        .unwrap();
        grid.transition(Refine).unwrap();
        assert_eq!(
            grid.cells().iter().map(|c| c.depth).collect::<Vec<_>>(),
            expected
        );
        assert_eq!(grid.volume_m3(), 4.0 * h);
    }
}

#[test]
fn aligned_walls_survive_and_subcell_dams_veto_atomically() {
    let mut cells = vec![column(-1.0, 0.25); 16];
    for i in [2, 3, 6, 7] {
        cells[i] = Cell {
            solid: true,
            bed: 3.0,
            ..Cell::default()
        };
    }
    let mut grid = WaterLod::new(4, 4, 1.0, cells.clone()).unwrap();
    grid.transition(Coarsen).unwrap();
    assert!(grid.cells()[1].solid);
    let coarse = grid.cells().to_vec();
    assert_eq!(grid.transition(Coarsen), Err(LodError::MixedWall));
    assert_eq!(grid.cells(), coarse);
    assert_eq!(grid.level(), 1);
    let mut edit = coarse.clone();
    edit[3].bed += 1.0;
    assert_eq!(grid.sync(&edit), Err(LodError::ChangedTerrain));
    assert_eq!(grid.cells(), coarse);
    grid.transition(Refine).unwrap();
    assert_eq!(grid.cells(), cells);
}

#[test]
fn an_actual_solver_step_survives_the_return_to_fine() {
    let mut grid = WaterLod::new(
        8,
        4,
        0.5,
        (0..32)
            .map(|i| column(0.0, if i % 8 < 4 { 1.0 } else { 0.0 }))
            .collect(),
    )
    .unwrap();
    grid.transition(Coarsen).unwrap();
    let (width, rows, dx) = grid.dimensions();
    let mut solver = ShallowWater::new(width, rows, dx, &[0.0; 8]).unwrap();
    // Dyadic initial depths with zero momentum make this seed exactly representable.
    for (i, c) in grid.cells().iter().enumerate() {
        solver
            .set_water(i % width, i / width, c.depth as f32, [0.0; 2])
            .unwrap();
    }
    let step = solver.advance(1.0 / 64.0, 1).unwrap();
    assert_eq!(step.remaining_seconds, 0.0);
    assert!(solver.cells()[2].depth > 0.0);
    grid.sync(solver.cells()).unwrap();
    let q = integrated_q(&grid);
    grid.transition(Refine).unwrap();
    close(grid.volume_m3(), solver.volume_m3());
    close(grid.volume_m3(), 4.0);
    assert!(grid.cells()[4].depth > 0.0);
    close(integrated_q(&grid)[0], q[0]);
}

#[test]
fn many_coarse_edits_keep_each_parent_inventory_local() {
    let mut grid = WaterLod::new(
        16,
        8,
        0.125,
        (0..128)
            .map(|i| column((i % 11) as f32 * 0.125, f64::from(i % 9) / 11.0))
            .collect(),
    )
    .unwrap();
    for step in 0..80 {
        grid.transition(Coarsen).unwrap();
        let mut coarse = grid.cells().to_vec();
        for (i, c) in coarse.iter_mut().enumerate() {
            c.depth = ((i * 37 + step * 5) % 31) as f64 / 17.0;
            c.discharge = [c.depth * 0.234, -c.depth * 0.813];
        }
        grid.sync(&coarse).unwrap();
        let volume = grid.volume_m3();
        grid.transition(Refine).unwrap();
        close(grid.volume_m3(), volume);
        for (i, c) in coarse.iter().enumerate() {
            let base = i / 8 * 32 + i % 8 * 2;
            let children = [0, 1, 16, 17].map(|offset| grid.cells()[base + offset]);
            assert!(children.iter().all(|kid| kid.depth >= 0.0));
            close(children.iter().map(|kid| kid.depth).sum(), 4.0 * c.depth);
            for axis in 0..2 {
                close(
                    children.iter().map(|kid| kid.discharge[axis]).sum(),
                    4.0 * c.discharge[axis],
                );
            }
        }
    }
}

#[test]
fn invalid_inputs_and_odd_edges_never_drop_water() {
    assert!(WaterLod::new(2, 2, 1.0, vec![]).is_err());
    assert!(WaterLod::new(1, 1, f32::NAN, vec![Cell::default()]).is_err());
    let mut grid = WaterLod::new(3, 2, 1.0, vec![column(0.0, 0.125); 6]).unwrap();
    assert_eq!(grid.transition(Coarsen), Err(LodError::UnalignedExtent));
    assert_eq!(grid.sync(&[Cell::default()]), Err(LodError::InvalidGrid));
    for invalid in [
        column(0.0, -0.01),
        column(0.0, f64::NAN),
        column(f32::INFINITY, 0.0),
        Cell {
            solid: true,
            depth: 1.0,
            ..Cell::default()
        },
        Cell {
            discharge: [1.0, 0.0],
            ..Cell::default()
        },
    ] {
        assert_eq!(grid.sync(&[invalid; 6]), Err(LodError::InvalidState));
        assert_eq!(grid.volume_m3(), 0.75);
    }
    let tiny = column(0.0, f64::from_bits(1));
    let mut thin = WaterLod::new(
        2,
        2,
        1.0,
        vec![tiny, Cell::default(), Cell::default(), Cell::default()],
    )
    .unwrap();
    assert_eq!(thin.transition(Coarsen), Err(LodError::InvalidState));
    assert_eq!(thin.volume_m3(), tiny.depth);
}

#[test]
fn distance_hysteresis_does_not_ping_pong_and_dispatch_covers_edges() {
    let mut grid = WaterLod::new(32, 18, 1.0, vec![Cell::default(); 576]).unwrap();
    assert_eq!(grid.suggest(24.0, 16.0, 24.0, 2), Ok(Hold));
    assert_eq!(grid.suggest(25.0, 16.0, 24.0, 2), Ok(Coarsen));
    grid.transition(Coarsen).unwrap();
    assert_eq!(grid.suggest(17.0, 16.0, 24.0, 2), Ok(Hold));
    assert_eq!(grid.suggest(15.0, 16.0, 24.0, 2), Ok(Refine));
    assert_eq!(grid.suggest(60.0, 16.0, 24.0, 2), Ok(Hold));
    assert_eq!(grid.suggest(60.0, 16.0, 24.0, 0), Ok(Refine));
    assert_eq!(
        grid.suggest(1.0, 16.0, 14.0, 2),
        Err(LodError::InvalidDistance)
    );
    let plan = Dispatch::new(32, 18, Refine).unwrap().unwrap();
    assert_eq!(plan.params, [32, 18, 1, 0]);
    assert_eq!(plan.workgroups, [2, 2, 1]);
    assert_eq!(
        Dispatch::new(512, 512, Coarsen)
            .unwrap()
            .unwrap()
            .workgroups,
        [32, 32, 1]
    );
    assert_eq!(Dispatch::new(1, 4, Coarsen), Err(LodError::UnalignedExtent));
    assert_eq!(
        Dispatch::new(u32::MAX - 1, 4, Refine),
        Err(LodError::InvalidGrid)
    );
    assert_eq!(Dispatch::new(32, 18, Hold), Ok(None));
}

#[test]
fn changed_momentum_preserves_a_subfilm_and_every_depth() {
    let depths = [1.0, 1.0e-19, 0.0, 0.375];
    let mut grid = WaterLod::new(2, 2, 0.5, depths.map(|h| column(0.0, h)).to_vec()).unwrap();
    grid.transition(Coarsen).unwrap();
    grid.sync(&[Cell {
        discharge: [-0.7, 0.875],
        ..grid.cells()[0]
    }])
    .unwrap();
    grid.transition(Refine).unwrap();
    for (c, h) in grid.cells().iter().zip(depths) {
        assert_eq!(c.depth, h);
    }
    let [qx, qz] = integrated_q(&grid);
    close(qx, -0.7);
    close(qz, 0.875);
}
