//! Optional standalone rustc harness. Uses cached dependencies and live terrain sources.
//! Not part of the cairn-procedural module graph.

#[path = "mod.rs"]
pub mod next_18_voxel_structure;
#[path = "../voxel_chunk.rs"]
pub mod voxel_chunk;
#[path = "../voxel_runtime.rs"]
pub mod voxel_runtime;
#[path = "../voxel_terrain.rs"]
pub mod voxel_terrain;
#[path = "../voxel_world.rs"]
pub mod voxel_world;

#[test]
fn ghost_pipeline_validates() {
    use naga::valid::{Capabilities, ValidationFlags, Validator};
    let shader = next_18_voxel_structure::PREVIEW_WGSL;
    let module = naga::front::wgsl::parse_str(shader)
        .unwrap_or_else(|error| panic!("{}", error.emit_to_string(shader)));
    Validator::new(ValidationFlags::all(), Capabilities::empty())
        .validate(&module)
        .unwrap_or_else(|error| panic!("{}", error.emit_to_string(shader)));
    assert_eq!(module.entry_points.len(), 2);
}

// End-to-end example. Build sideways, rotate, carve the arch, then export the
// same payloads a host would receive. No file is written by default.
#[path = "../voxel_glb.rs"]
pub mod voxel_glb;

#[test]
fn gate_across_eight_chunks() {
    use next_18_voxel_structure::{Footing, Pose, Structure, Yaw, apply, preview};
    use std::io::Write;
    use voxel_runtime::TerrainRuntime;

    let focus = [0, 5, 0];
    let anchor = [0, 84, 0];
    let mut rt = TerrainRuntime::new(42);
    rt.tick(focus, 1, 1, 27, 27).unwrap();
    let mut wall = Structure::new(Pose {
        anchor,
        yaw: Yaw::Y90,
    });
    for x in -13i32..=13 {
        for y in 0..=18 {
            for z in -4i32..=4 {
                let a = x.abs();
                let b = z.abs();
                let tower = (a - 9).abs().max(b);
                let band = matches!(y, 0 | 1 | 8 | 15 | 16);
                let merlon = (a + b) % 2 == 1;
                let slit = (a == 9 && (4..7).contains(&y))
                    || ((a == 8 || a == 10) && (11..14).contains(&y));
                let side = if band || y > 16 { 4 } else { 3 };
                let body = tower <= side && (y <= 16 || tower == 4 && merlon) && !slit;
                let span = a <= 5 && b <= 2 && (y <= 11 || y == 12 && b == 2 && merlon);
                if body || span {
                    let material = match () {
                        _ if y == 0 || y == 8 && body || y == 15 => 4,
                        _ if y == 16 || y == 11 && span => 6,
                        _ if y == 1 || tower == 3 && (a - 9).abs() == b => 5,
                        _ => 1,
                    };
                    wall.set([x, y, z], material);
                }
            }
        }
    }
    apply(&mut rt, None, Some(&wall), Footing::Free).unwrap();
    rt.tick(focus, 1, 1, 0, 27).unwrap();
    let mut gate = wall.clone();
    gate.pose.yaw = Yaw::Y0;
    for x in -5i32..=5 {
        let height = [9, 9, 8, 7, 5, 0][x.unsigned_abs() as usize];
        for y in 0..=10 {
            for z in -3i32..=3 {
                if y < height {
                    gate.set([x, y, z], 0);
                } else if z.abs() >= 2 && (x.abs() == 5 && y < 6 || y < height + 2) {
                    gate.set([x, y, z], if x == 0 { 7 } else { 5 });
                }
            }
        }
    }
    let ghost = preview(rt.world(), Some(&wall), Some(&gate), Footing::Free).unwrap();
    ghost.validate().unwrap();
    let count = ghost.footprint().cells.len();
    assert_eq!(ghost.instances(anchor).unwrap().len(), count);
    let edits = apply(&mut rt, Some(&wall), Some(&gate), Footing::Free).unwrap();
    assert_eq!(edits.chunks.len(), 8);
    assert_eq!(rt.world().voxel(anchor), 0);
    let frame = rt.tick(focus, 1, 1, 0, 27).unwrap();
    assert_eq!(frame.cook_remaining, 0);
    let volume: usize = rt
        .chunks()
        .flat_map(|c| &c.colliders)
        .map(|b| b.size().into_iter().product::<f32>() as usize)
        .sum();
    assert_eq!(volume, count);
    let mut bytes = Vec::new();
    voxel_glb::write_glb(
        &rt,
        anchor,
        |id| match id {
            4 => [0.055, 0.080, 0.11, 1.0],
            5 => [0.70, 0.57, 0.39, 1.0],
            6 => [0.025, 0.33, 0.29, 1.0],
            7 => [0.93, 0.36, 0.04, 1.0],
            _ => [0.19, 0.27, 0.33, 1.0],
        },
        &mut bytes,
    )
    .unwrap();
    assert_eq!(&bytes[..4], b"glTF");
    if let Some(path) = std::env::var_os("CAIRN_GATE_GLB") {
        std::fs::File::create_new(path)
            .unwrap()
            .write_all(&bytes)
            .unwrap();
    }
    let tris: usize = rt.chunks().map(|c| c.surface.indices.len() / 3).sum();
    println!(
        "{count} solid voxels, {tris} triangles, {} edits, {} GLB bytes",
        edits.after.len(),
        bytes.len()
    );
}
