//! Optional standalone check against built cairn-procedural and Naga libraries.
//! Kept outside the module tree so the procedural crate needs no GPU dependencies.

pub use cairn_procedural::{voxel_chunk, voxel_terrain};

#[path = "mod.rs"]
pub mod next_14_hydrology;

#[test]
fn wgsl_helpers_validate_in_vertex_and_fragment_stages() {
    let source = format!(
        "{}\n{}",
        next_14_hydrology::HYDROLOGY_WGSL,
        r#"
        @group(0) @binding(0) var tile: texture_2d<f32>;

        @vertex
        fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
            let pos = cairn_hydro_vertex(tile, vec2<i32>(0), (i / 4u) % 5u, i % 4u);
            return vec4<f32>(pos, 1.0);
        }

        @fragment
        fn fs() -> @location(0) vec4<f32> {
            let c = cairn_hydro_load(tile, vec2<i32>(0));
            return vec4<f32>(c.current_xz, c.depth, cairn_hydro_above(c, 0.0));
        }
        "#
    );
    let module = naga::front::wgsl::parse_str(&source)
        .unwrap_or_else(|err| panic!("{}", err.emit_to_string(&source)));
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    )
    .validate(&module)
    .unwrap_or_else(|err| panic!("{}", err.emit_to_string(&source)));
}
