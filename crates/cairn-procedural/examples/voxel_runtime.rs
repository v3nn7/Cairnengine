//! Editable streamed mesh/collider runtime; optionally exports the exact cooked geometry as a GLB
//! accepted by Cairn's existing asset importer. Never overwrites an existing file.
use cairn_procedural::{
    voxel_chunk::AIR_ID,
    voxel_glb::{terrain_color, write_glb},
    voxel_runtime::TerrainRuntime,
    voxel_terrain::surface_height,
};
use std::io::Write;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let target = args.next();
    let before = args.next();
    if args.next().is_some() {
        return Err("usage: voxel_runtime [new-edited.glb [new-baseline.glb]]".into());
    }
    let seed = 42;
    let focus = [0, 1, 0];
    let mut rt = TerrainRuntime::new(seed);
    loop {
        let d = rt.tick(focus, 1, 1, 3, 3)?;
        if d.stream_remaining == 0 && d.cook_remaining == 0 {
            break;
        }
    }
    if let Some(path) = before {
        export(&rt, &path)?;
    }
    // Dig a passage with a step down and a visible cut across the chunk boundary x=0.
    for z in -2..=2 {
        for x in -9..=9 {
            let top = surface_height(seed, x, z);
            for y in top - (2 + (x + 9) / 4)..=top {
                rt.set_voxel([x, y, z], AIR_ID);
            }
        }
    }
    let mut patches = 0;
    loop {
        let d = rt.tick(focus, 1, 1, 0, 2)?;
        patches += d.replaced.len();
        if d.cook_remaining == 0 {
            break;
        }
    }
    let triangles: usize = rt.chunks().map(|c| c.surface.indices.len() / 3).sum();
    let boxes: usize = rt.chunks().map(|c| c.colliders.len()).sum();
    assert!(triangles > 0 && boxes > 0 && patches > 0);
    println!(
        "{} cooked chunks; {patches} refreshed after the edit; {triangles} triangles; {boxes} exact collision boxes",
        rt.chunks().count()
    );
    if let Some(path) = target {
        export(&rt, &path)?;
    }
    Ok(())
}

fn export(rt: &TerrainRuntime, path: &std::ffi::OsStr) -> std::io::Result<()> {
    let mut glb = Vec::new();
    write_glb(rt, [8, 16, 8], terrain_color, &mut glb)?;
    std::fs::File::create_new(path)?.write_all(&glb)?;
    println!(
        "wrote {} bytes to {}",
        glb.len(),
        std::path::Path::new(path).display()
    );
    Ok(())
}
