//! Standalone check for the renderer's Naga test target.
//! Kept out of cairn-scene's module tree so the CPU crate stays renderer-free.

#[test]
fn skinning_shader_and_vertex_strides_match_the_renderer() {
    let source = include_str!("skin.wgsl");
    let module = naga::front::wgsl::parse_str(source)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));
    let mut validator = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    );
    validator
        .validate(&module)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));
    let entry = &module.entry_points[0];
    assert_eq!(entry.stage, naga::ShaderStage::Compute);
    assert_eq!(entry.workgroup_size, [64, 1, 1]);
    assert_eq!(entry.name, "skin_pose");
    let mut strides = [0; 6];
    for (_, global) in module.global_variables.iter() {
        let b = global.binding.as_ref().unwrap();
        assert_eq!(b.group, 0);
        if let naga::TypeInner::Array { stride, .. } = module.types[global.ty].inner {
            strides[b.binding as usize] = stride;
        }
        let naga::AddressSpace::Storage { access } = global.space else {
            panic!("expected storage at binding {}", b.binding);
        };
        assert_eq!(access.contains(naga::StorageAccess::STORE), b.binding >= 4);
    }
    assert_eq!(strides, [24, 24, 32, 64, 24, 24]);
}
