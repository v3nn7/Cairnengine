//! Standalone rustc --test entry point. No crate root or Cargo changes required.
#![allow(dead_code)]
#[path = "../forward_source.rs"]
mod forward_source;
#[path = "../probes.rs"]
mod probes;
#[path = "../shader_check.rs"]
mod shader_check;
#[path = "../ssr.rs"]
mod ssr;
pub use shader_check::validate_wgsl_source;

#[path = "mod.rs"]
mod next_52_reflection_probes;

// Use the real local-light shader and SSR composer without their pass owners.
mod next_51_local_light_shadow {
    pub const RECEIVER_WGSL: &str = include_str!("../next_51_local_light_shadow/receive.wgsl");
}
const FORWARD_WGSL: &str = include_str!("../next_07_screen_reflect/surface.wgsl");
#[path = "../next_07_screen_reflect/forward.rs"]
mod mrt;

#[test]
fn reflection52_mrt_preserves_the_selected_fallback() {
    for (transport, local) in [(false, false), (true, false), (false, true), (true, true)] {
        let source = forward_source::runtime_source(transport, local);
        let with_probes = next_52_reflection_probes::forward_variant(&source).unwrap();
        let shader = mrt::opaque_variant(&with_probes).unwrap();
        // Check unused globals as well as the resources required by fs_main.
        let module = naga::front::wgsl::parse_str(&shader).unwrap();
        let mut slots = std::collections::BTreeMap::new();
        for (_, var) in module.global_variables.iter() {
            let Some(binding) = var.binding.as_ref() else {
                continue;
            };
            if binding.group == next_52_reflection_probes::BIND_GROUP {
                assert!(
                    slots
                        .insert(binding.binding, var.name.as_deref().unwrap())
                        .is_none(),
                    "resource collision at slot {}",
                    binding.binding
                );
            }
        }
        assert_eq!(slots.contains_key(&2), transport);
        assert_eq!(slots.get(&8).copied(), local.then_some("lls_atlas"));
        assert_eq!(slots.get(&9).copied(), local.then_some("lls_lights"));
        for (index, name) in [
            (3, "csm"),
            (10, "rp52"),
            (11, "rp52_maps"),
            (12, "rp52_sampler"),
        ] {
            assert_eq!(slots.get(&index), Some(&name));
        }
        assert!(shader.contains("n, roughness, env_radiance,"));
        assert!(shader.contains("mirror_fresnel * ibl_strength * ibl_ao * transmission"));
        assert!(
            shader.find("env_radiance = rp52_environment").unwrap()
                < shader.find("let ibl_spec =").unwrap()
        );
    }
}
