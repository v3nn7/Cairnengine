//! Experimental +Y-up, metre-scale outdoor atmosphere. See README.md for call sites.

/// Standalone replacement for the existing sky shader, with the same entry points.
pub const SKY_WGSL: &str = concat!(
    include_str!("atmosphere.wgsl"),
    "\n",
    include_str!("sky.wgsl"),
);

/// Append once to the scene shader. Provides cairn_aerial_perspective().
pub const SURFACE_WGSL: &str = concat!(
    include_str!("atmosphere.wgsl"),
    "\n",
    include_str!("surface.wgsl"),
);

#[cfg(test)]
mod gpu;

#[cfg(test)]
mod tests {
    use super::*;

    fn validate(source: &str) -> naga::Module {
        let module = naga::front::wgsl::parse_str(source)
            .unwrap_or_else(|err| panic!("{}", err.emit_to_string(source)));
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .unwrap_or_else(|err| panic!("{}", err.emit_to_string(source)));
        module
    }

    #[test]
    fn sky_matches_pipeline() {
        let sky = validate(SKY_WGSL);
        assert_eq!(sky.entry_points.len(), 2);
        assert_eq!(sky.entry_points[0].name, "vs_sky");
        assert_eq!(sky.entry_points[1].name, "fs_sky");
        let bindings: Vec<_> = sky
            .global_variables
            .iter()
            .filter_map(|(_, global)| global.binding.as_ref())
            .map(|slot| (slot.group, slot.binding))
            .collect();
        assert_eq!(bindings, [(0, 0)]);
        let scene = validate(&[include_str!("../shader.wgsl"), SURFACE_WGSL].join("\n"));
        let camera_layout = |module: &naga::Module| {
            let camera = module
                .global_variables
                .iter()
                .find(|(_, var)| var.name.as_deref() == Some("camera"))
                .unwrap()
                .1;
            let naga::TypeInner::Struct { members, .. } = &module.types[camera.ty].inner else {
                panic!("camera uniform must be a struct");
            };
            members
                .iter()
                .map(|field| (field.name.clone(), field.offset))
                .collect::<Vec<_>>()
        };
        let prefix = camera_layout(&sky);
        assert_eq!(prefix.len(), 8);
        assert!(camera_layout(&scene).starts_with(&prefix));
    }

    #[test]
    fn surface_helpers_compose_with_scene() {
        // Use the real bindings and exercise the call without rewriting the host shader.
        let scene = include_str!("../shader.wgsl");
        let probe = r#"
            @fragment fn test_atmosphere(@location(0) p: vec3f) -> @location(0) vec4f {
                return vec4f(cairn_aerial_perspective(vec3f(0.18), p, 0.0), 1.0);
            }
        "#;
        let combined = validate(&[scene, SURFACE_WGSL, probe].join("\n"));
        assert!(combined.entry_points.iter().any(|entry| {
            entry.name == "fs_main" && entry.stage == naga::ShaderStage::Fragment
        }));
        assert!(
            validate(include_str!("atmosphere.wgsl"))
                .global_variables
                .is_empty()
        );
    }
}
