use cairn_procedural::{
    next_18_voxel_structure::{Footing, Pose, Structure, Yaw},
    next_19_structural_support::Support,
    next_20_world_journal::WorldJournal,
    next_21_poi_placement::PoiRule,
    voxel_terrain::{GRASS, surface_height},
    voxel_world::{VoxelEdit, VoxelWorld},
    world_simulation::{WaterRegion, WorldBudget, WorldSimulation, WorldView},
};
use std::path::PathBuf;

fn journal_path(label: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "cairn-integrated-{label}-{}-{}.cwj",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ))
}

fn budget() -> WorldBudget {
    WorldBudget {
        stream: 256,
        cook: 256,
        far: 16,
        water_substeps: 8,
        request_hydrology: false,
    }
}
#[test]
fn same_edit_controls_storage_support_poi_and_biome_residency() {
    let path = journal_path("poi");
    let seed = 42;
    let rule = PoiRule {
        prefab_id: 77,
        ground: GRASS,
        spacing: 1,
        radius: 0,
        max_drop: 0,
        clearance: 2,
        weight: 1,
        min_y: -17,
        max_y: 47,
    };
    let journal = WorldJournal::create(&path, VoxelWorld::new(seed).snapshot()).unwrap();
    let mut world = WorldSimulation::from_journal(journal, vec![rule]).unwrap();
    let view = WorldView {
        focus: [0, 1, 0],
        horizontal: 1,
        vertical: 2,
        distant: 5,
        anchor: [0; 3],
    };
    let frame = world.tick(view, budget(), 0.).unwrap();
    assert_eq!(frame.biome_added.len(), 9);
    assert!(!frame.poi_added.is_empty());
    assert!(!frame.far.uploads.is_empty());
    let p = frame.poi_added[0];
    let [x, y, z] = p.support;
    let mut structure = Structure::new(Pose {
        anchor: [x, y + 1, z],
        yaw: Yaw::Y0,
    });
    structure.set([0, 0, 0], 41);
    structure.set([0, 1, 0], 42);
    let batch = world
        .replace_structure(0, None, Some(&structure), Footing::Base)
        .unwrap();
    assert_eq!((batch.revision, batch.changed), (1, 2));
    assert_eq!(
        world.support().support_at([x, y + 2, z]),
        Some(Support::Connected)
    );
    let frame = world.tick(view, budget(), 0.).unwrap();
    assert!(frame.poi_removed.contains(&p));
    assert!(frame.biome_added.is_empty());
    let stale = world.edit(
        0,
        &[VoxelEdit {
            position: p.support,
            value: 0,
        }],
    );
    assert!(stale.is_err());
    let edit = world
        .edit(
            1,
            &[VoxelEdit {
                position: p.support,
                value: 0,
            }],
        )
        .unwrap();
    assert_eq!(edit.revision, 2);
    // Natural slopes may support this column from the side; record consistency instead of guessing.
    assert_eq!(world.runtime().world().voxel([x, y, z]), 0);
    assert_eq!(world.runtime().world().voxel([x, y + 2, z]), 42);
    let far = WorldView {
        focus: [20, 1, -20],
        ..view
    };
    let frame = world.tick(far, budget(), 0.).unwrap();
    assert_eq!(frame.biome_removed.len(), 9);
    assert!(world.biome([0, 0]).is_none());
    drop(world);
    let reopened = WorldJournal::open(&path).unwrap();
    assert_eq!(reopened.revision(), 2);
    assert_eq!(reopened.runtime().world().voxel(p.support), 0);
    assert_eq!(reopened.runtime().world().voxel([x, y + 1, z]), 41);
    drop(reopened);
    std::fs::remove_file(path).unwrap();
}
#[test]
fn hydrology_seeds_once_and_lod_and_excavation_preserve_the_same_mass() {
    // Revision-1 river at x 0, z -86; the patch crosses the signed x=-1/0 chunk boundary.
    let path = journal_path("water");
    let journal = WorldJournal::create(&path, VoxelWorld::new(42).snapshot()).unwrap();
    let mut world = WorldSimulation::from_journal(journal, vec![]).unwrap();
    world
        .request_water(WaterRegion {
            origin: [-1, -6],
            size: [2, 1],
        })
        .unwrap();
    world.prime_water().unwrap();
    let p = [0, -86];
    let old = world.water().unwrap().sample(p).unwrap();
    let bed = old.bed;
    assert_eq!(old.depth, 112. / 256.);
    assert_eq!(bed as i32, surface_height(42, p[0], p[1]) + 1);
    let volume = world.water().unwrap().volume_m3();
    assert!(volume > 0.);
    let pixels = world.surface_texels([0, -6], 0).unwrap();
    let ix = (p[1] + 96 + 1) as usize * cairn_procedural::next_14_hydrology::TILE_EDGE + 1;
    assert_eq!(pixels[ix][1], 112. / 256.);
    assert_eq!(pixels[ix][0], bed + 112. / 256.);
    let mut view = WorldView {
        focus: [100, 1, -6],
        horizontal: 0,
        vertical: 0,
        distant: 1,
        anchor: [0; 3],
    };
    for _ in 0..3 {
        world.tick(view, budget(), 1. / 60.).unwrap();
    }
    assert!(world.water().unwrap().level() > 0);
    world
        .edit(
            0,
            &[VoxelEdit {
                position: [p[0], bed as i32 - 1, p[1]],
                value: 0,
            }],
        )
        .unwrap();
    let w = world.water().unwrap();
    assert_eq!(w.level(), 0);
    assert_eq!(w.sample(p).unwrap().bed, bed - 1.);
    let texels = world
        .surface_texels([0, -6], 0)
        .expect("edit must not make the rendered solver surface disappear");
    let current = w.sample(p).unwrap();
    assert_eq!(texels[ix][1], current.depth as f32);
    assert_eq!(
        texels[ix][0],
        current.surface_y().unwrap_or(f64::from(current.bed)) as f32
    );
    assert!((w.volume_m3() - volume).abs() < 1e-8);
    view.focus = [0, 0, -6];
    for _ in 0..10 {
        world.tick(view, budget(), 1. / 60.).unwrap();
    }
    assert!((world.water().unwrap().volume_m3() - volume).abs() < 1e-8);
    assert_eq!(world.revision(), 1);
    assert!(
        world
            .request_water(WaterRegion {
                origin: [2, 0],
                size: [2, 1]
            })
            .is_err()
    );
    view.focus = [100, 1, -6];
    world.tick(view, budget(), 0.).unwrap();
    let lod = world.water().unwrap().level();
    assert!(lod > 0);
    let mut writer = WorldJournal::open(&path).unwrap();
    writer
        .commit(
            1,
            &[VoxelEdit {
                position: [1, 299, 0],
                value: 41,
            }],
        )
        .unwrap();
    let location = [p[0], bed as i32 - 2, p[1]];
    assert!(
        world
            .edit(
                1,
                &[VoxelEdit {
                    position: location,
                    value: 0
                }]
            )
            .is_err()
    );
    assert_eq!(world.revision(), 1);
    assert_ne!(world.runtime().world().voxel(location), 0);
    assert_eq!(world.water().unwrap().level(), lod);
    assert!((world.water().unwrap().volume_m3() - volume).abs() < 1e-8);
    drop(writer);
    drop(world);
    std::fs::remove_file(path).unwrap();
}
