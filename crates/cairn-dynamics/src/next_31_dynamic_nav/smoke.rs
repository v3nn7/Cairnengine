//! Standalone integration tests for rustc --test with cached cairn_procedural
//! and naga libraries. This file is deliberately outside the dynamics module tree.

#[path = "mod.rs"]
pub mod next_31_dynamic_nav;

use cairn_procedural::{
    voxel_chunk::{AIR_ID, CHUNK_SIZE},
    voxel_runtime::{TerrainFrame, TerrainRuntime},
};
use next_31_dynamic_nav::{COLUMN_MASKS_WGSL, DynamicNav, EDGE, Limits, Request};

fn ingest(nav: &mut DynamicNav, terrain: &TerrainRuntime, frame: &TerrainFrame) {
    for &coord in &frame.removed {
        nav.remove(coord);
    }
    for payload in &frame.replaced {
        let chunk = terrain.world().chunk(payload.coord).unwrap();
        nav.stage(payload.coord, payload.version, chunk.as_slice())
            .unwrap();
    }
}

#[test]
fn edited_terrain_reroutes_at_the_physics_revision_then_unloads() {
    assert_eq!(EDGE, CHUNK_SIZE);
    assert_eq!(AIR_ID, 0);
    let mut terrain = TerrainRuntime::new(15);
    let mut nav = DynamicNav::new(1, 1);
    let focus = [0, 4, 0]; // Above generator terrain.
    for x in 1..=3 {
        for z in 2..=3 {
            assert!(terrain.set_voxel([x, 64, z], 3));
        }
    }
    let frame = terrain.tick(focus, 0, 0, 1, 1).unwrap();
    ingest(&mut nav, &terrain, &frame);
    assert_eq!(nav.rebuild(1), 1);
    let req = Request {
        id: 12,
        start: [1, 65, 2],
        goal: [3, 65, 2],
        limits: Limits::default(),
    };
    nav.submit(req).unwrap();
    let before = nav.advance(8).pop().unwrap().outcome.unwrap();
    assert_eq!(before.cost, 2);

    assert!(terrain.set_voxel([2, 64, 2], AIR_ID));
    let frame = terrain.tick(focus, 0, 0, 0, 0).unwrap();
    assert_eq!(frame.cook_remaining, 1);
    ingest(&mut nav, &terrain, &frame);
    assert!(nav.is_current(&before));

    let frame = terrain.tick(focus, 0, 0, 0, 1).unwrap();
    ingest(&mut nav, &terrain, &frame);
    assert!(!nav.is_current(&before));
    nav.submit(req).unwrap();
    assert!(nav.advance(8).is_empty());
    nav.rebuild(1);
    let after = nav.advance(8).pop().unwrap().outcome.unwrap();
    assert_eq!(after.cost, 4);
    assert!(!after.cells.contains(&[2, 65, 2]));
    let frame = terrain.tick([1, 4, 0], 0, 0, 1, 0).unwrap();
    ingest(&mut nav, &terrain, &frame);
    assert!(!nav.is_current(&after));
    assert_eq!(nav.resident_chunks(), 0);
}

#[test]
fn validate_compute_shader() {
    let module = naga::front::wgsl::parse_str(COLUMN_MASKS_WGSL).unwrap();
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    )
    .validate(&module)
    .unwrap();
    let entry = &module.entry_points[0];
    assert_eq!(entry.name, "column_masks");
    assert_eq!(entry.stage, naga::ShaderStage::Compute);
    assert_eq!(entry.workgroup_size, [64, 1, 1]);
}
