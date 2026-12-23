//! Run: cargo run --locked -p cairn-procedural --example stream_voxels
//! Headless engine entry point; no editor scene or GPU is required.
use cairn_procedural::{
    voxel_chunk::AIR_ID,
    voxel_terrain::surface_height,
    voxel_world::{VoxelWorld, split_cell},
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let seed = 42;
    let p = [-1, surface_height(seed, -1, 17), 17];
    let (chunk, _) = split_cell(p);
    let mut w = VoxelWorld::new(seed);
    let mut frames = 0;
    loop {
        frames += 1;
        let tick = w.stream_to(chunk, 1, 1, 3)?;
        if tick.remaining == 0 {
            break;
        }
    }
    let before = w.voxel(p);
    assert_ne!(before, AIR_ID);
    w.set_voxel(p, AIR_ID);
    let meshed = w
        .take_dirty(2)
        .into_iter()
        .map(|pos| w.mesh(pos).unwrap().len())
        .sum::<usize>();
    let save = serde_json::to_string(&w.snapshot())?;
    w.stream_to([100, 0, 100], 0, 0, 32)?;
    assert!(w.chunk(chunk).is_none());
    let mut reopened = VoxelWorld::from_snapshot(serde_json::from_str(&save)?)?;
    reopened.stream_to(chunk, 0, 0, 1)?;
    let (_, local) = split_cell(p);
    let [x, y, z] = local.map(usize::from);
    assert_eq!(reopened.chunk(chunk).unwrap().get(x, y, z), Some(AIR_ID));
    println!(
        "seed={seed}; 27 chunks in {frames} streaming steps; first two meshes: {meshed} exposed faces"
    );
    println!(
        "dug {p:?}; restored edit from {} JSON bytes instead of saving 27 dense chunks",
        save.len()
    );
    Ok(())
}
