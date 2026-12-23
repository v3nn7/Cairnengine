//! Print CPU joint matrices at the start and end of the bundled two-joint glTF.
use anyhow::Result;
use cairn_scene::gltf_rig::decode_gltf_skin;
fn main() -> Result<()> {
    let (rig, clip) = decode_gltf_skin(
        include_bytes!("joint_palette.gltf"),
        &[include_bytes!("joint_palette.bin")],
        0,
        0,
        Some(0),
    )?;
    let mut sampler = rig.bind_clip(&clip)?;
    for seconds in [0., clip.duration] {
        let palette = sampler.sample_at(seconds)?;
        println!("t={seconds:.2} seconds, {} joints", palette.len());
        for (i, m) in palette.iter().enumerate() {
            println!("  joint {i}: {:?}", m.to_cols_array());
        }
    }
    Ok(())
}
