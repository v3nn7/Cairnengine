//! Standalone rustc test root. Resolve public engine APIs from cached rlibs.
pub use cairn_render::{
    HeadlessGpu, OffscreenTarget, geometry_gen, gltf_import, mesh, mesh_simplify,
    validate_wgsl_source,
};

#[path = "mod.rs"]
pub mod next_02_mesh_lod;

/// Optional local GLBs. The in-crate tests have no external asset dependency.
#[test]
fn imported_models() {
    let Some(paths) = std::env::var_os("CAIRN_LOD_MODELS") else {
        return;
    };
    for path in std::env::split_paths(&paths) {
        let model = gltf_import::import_gltf_file(&path).unwrap();
        let lods = next_02_mesh_lod::IndexLods::cook(&model).unwrap();
        let mut counts = vec![0; lods.ranges.level_count()];
        for (part, base) in model.parts.iter().enumerate() {
            let r = &base.indices;
            let original: std::collections::HashSet<_> = model.indices
                [r.start as usize..r.end as usize]
                .iter()
                .copied()
                .collect();
            for (level, count) in counts.iter_mut().enumerate() {
                let r = lods.ranges.range(part, level as u8).unwrap();
                let indices = &lods.indices[r.start as usize..r.end as usize];
                assert_eq!(indices.len() % 3, 0);
                assert!(indices.iter().all(|i| original.contains(i)));
                *count += indices.len() / 3;
            }
        }
        println!(
            "{} ({} parts), triangles {counts:?}",
            path.display(),
            model.parts.len()
        );
        assert_eq!(counts[0], model.indices.len() / 3);
        assert!(counts.windows(2).all(|w| w[0] > w[1] && w[1] > 0));
    }
}
