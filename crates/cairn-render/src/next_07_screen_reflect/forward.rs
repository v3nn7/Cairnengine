//! Compose just the Shaded mesh variant in memory, once per pipeline.
use super::FORWARD_WGSL;
use anyhow::{Context, Result, ensure};

fn replace_one(source: &mut String, needle: &str, replacement: &str) -> Result<()> {
    ensure!(
        source.matches(needle).count() == 1,
        "SSR requires one forward shader anchor {needle:?}"
    );
    *source = source.replacen(needle, replacement, 1);
    Ok(())
}

/// Accept the original shader or the composed forward source (with or without probes).
/// On incompatible shader changes, keep the original pipelines and report this error.
pub fn opaque_variant(source: &str) -> Result<String> {
    let mut src = source.replace("\r\n", "\n");
    let signature = "fn fs_main(in: VertexOutput) -> SsrSurface {";
    replace_one(
        &mut src,
        "fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {",
        signature,
    )?;

    // Aerial perspective is affine in lit. Capture its existing transmission
    // without a second atmosphere evaluation or any change to in-scattering.
    let transmission = if src.contains("var final_rgb = cairn_aerial_perspective(") {
        replace_one(
            &mut src,
            "fn cairn_aerial_perspective(lit: vec3f, world_pos: vec3f, edge_fade: f32) -> vec3f {",
            "fn cairn_aerial_perspective(lit: vec3f, world_pos: vec3f, edge_fade: f32, transmission: ptr<function, vec3f>) -> vec3f {",
        )?;
        replace_one(
            &mut src,
            "let color = ca_composite(path, lit);",
            "*transmission = path.transmittance;\n    let color = ca_composite(path, lit);",
        )?;
        replace_one(
            &mut src,
            "var final_rgb = cairn_aerial_perspective(lit, in.world_pos, 0.0);",
            "var transmission: vec3f;\n    let final_rgb = cairn_aerial_perspective(lit, in.world_pos, 0.0, &transmission);",
        )?;
        "transmission"
    } else {
        ensure!(
            src.contains("var final_rgb = mix(lit, horizon_col, fog);"),
            "unknown SSR fog model"
        );
        "(1.0 - fog)"
    };

    // The normal and roughness already include the material maps and wet route.
    // Replace only the debug/tonemap tail of the Shaded-only entry point.
    let start = src.find(signature).context("SSR mesh entry point")?;
    let end = start + src[start..].find("\n}").context("SSR mesh function end")?;
    let mesh = &src[start..end];
    ensure!(
        mesh.contains("let ibl_spec = env_radiance * mirror_fresnel * ibl_strength * ibl_ao;"),
        "unrecognized forward specular response"
    );
    let tail = start
        + mesh
            .find("let mode = camera.debug_flags.x;")
            .context("SSR shaded output")?;
    ensure!(
        src[tail..end].contains("if mode < 0.5 { return vec4<f32>(final_rgb, 1.0); }"),
        "unrecognized forward HDR output"
    );
    src.replace_range(tail..end, &format!(
        "return ssr_surface(vec4<f32>(final_rgb, 1.0), n, roughness, env_radiance,\n        mirror_fresnel * ibl_strength * ibl_ao * {transmission});"
    ));
    src.push('\n');
    src.push_str(FORWARD_WGSL);
    crate::validate_wgsl_source(&src, "SSR opaque variant")?;
    Ok(src)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn production_atmosphere_preserves_transmission_with_and_without_probes() {
        for probes in [false, true] {
            let source = crate::forward_source::source(probes);
            let shader = opaque_variant(&source).unwrap();
            assert!(shader.contains("ibl_ao * transmission"));
            assert!(shader.contains("*transmission = path.transmittance;"));
        }
    }

    #[test]
    fn shaded_variant_preserves_other_entry_points_and_detects_drift() {
        let template = include_str!("../shader.wgsl");
        let shader = opaque_variant(template).unwrap();
        assert!(shader.contains("fn fs_grid("));
        assert!(shader.contains("fn vs_shadow("));
        assert!(shader.contains("ibl_ao * (1.0 - fog)"));
        assert!(opaque_variant(&template.replace("ibl_strength", "changed_strength")).is_err());
        assert!(opaque_variant(&shader).is_err());
    }
}
