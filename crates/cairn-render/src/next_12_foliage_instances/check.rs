//! Standalone test root for the cached-library check. Never imported by cairn-render.
#![allow(dead_code, unused_imports)]

#[path = "../depth.rs"]
mod depth;
mod draw_check;
#[path = "../foliage_wind.rs"]
mod foliage_wind;
#[path = "../forward_source.rs"]
mod forward_source;
#[path = "../instancing.rs"]
mod instancing;
#[path = "../mesh.rs"]
mod mesh;
#[path = "mod.rs"]
mod next_12_foliage_instances;
#[path = "../shader_check.rs"]
mod shader_check;
#[path = "../../../cairn-components/src/comp_terrain_foliage.rs"]
mod terrain;

#[test]
fn foliage_with_composed_forward_materials() {
    for probes in [false, true] {
        let source = format!(
            "{}\n{}",
            forward_source::source(probes),
            next_12_foliage_instances::WGSL
        );
        shader_check::validate_wgsl_source(&source, "forward + foliage").unwrap();
    }
}
