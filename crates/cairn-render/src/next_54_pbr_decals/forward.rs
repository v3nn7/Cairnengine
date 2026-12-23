use anyhow::{Context, Result, ensure};

/// Input is the result of `crate::forward_source::source(probes)`.
/// Fail closed on incompatible templates and leave the original source intact.
pub fn forward_variant(source: &str) -> Result<String> {
    let mut result = source.replace("\r\n", "\n");
    let signature = "fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {";
    ensure!(
        result.matches(signature).count() == 1,
        "unknown forward entry point"
    );
    ensure!(
        !result.contains("pbr_decals_apply"),
        "decals already present"
    );
    let start = result.find(signature).unwrap();
    let end = start
        + result[start..]
            .find("\n}")
            .context("missing end of fs_main")?;
    let mut body = result[start..end].to_owned();
    for name in ["albedo", "roughness", "metallic", "mat_ao"] {
        let immutable = format!("let {name} = ");
        let mutable = format!("var {name} = ");
        ensure!(
            body.matches(&immutable).count() + body.matches(&mutable).count() == 1,
            "unknown forward declaration for {name}"
        );
        body = body.replacen(&immutable, &mutable, 1);
    }
    // Apply above lighting, after the base normal map, procedural bump and wet route.
    let anchor = "let ndotl = max(dot(n, l), 0.0);";
    ensure!(
        body.matches(anchor).count() == 1,
        "unknown forward lighting boundary"
    );
    body.insert_str(
        body.find(anchor).unwrap(),
        r#"let stamped = pbr_decals_apply(
        in.world_pos, geo_n, dx, dy,
        DecalSurface(albedo, n, vec3f(mat_ao, roughness, metallic))
    );
    albedo = stamped.albedo;
    n = stamped.normal;
    mat_ao = stamped.orm.x;
    roughness = stamped.orm.y;
    metallic = stamped.orm.z;
    "#,
    );
    result.replace_range(start..end, &body);
    result.push('\n');
    result.push_str(super::WGSL);
    crate::validate_wgsl_source(&result, "forward PBR decals")?;
    Ok(result)
}
