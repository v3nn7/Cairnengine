//! Production forward shader composition. Keep the uncomposed WGSL template
//! independently parseable for isolated module tests. Every anchor is unique
//! and checked so source drift fails immediately instead of silently disabling
//! a feature.

fn patch(src: &mut String, before: &str, after: &str) {
    assert_eq!(
        src.matches(before).count(),
        1,
        "forward WGSL anchor: {before}"
    );
    *src = src.replacen(before, after, 1);
}

/// With `probes=true`, the scene layout must expose transport group 1/binding 2.
/// False requires exactly the legacy forward bindings.
pub fn source(probes: bool) -> String {
    let mut scene = include_str!("shader.wgsl").replace("\r\n", "\n");
    patch(
        &mut scene,
        "let albedo = in.color * select",
        "var albedo = in.color * select",
    );
    patch(
        &mut scene,
        "let roughness = pow(saturate(",
        "var roughness = pow(saturate(",
    );
    patch(
        &mut scene,
        "let metallic = clamp(in.pbr.y",
        "var metallic = clamp(in.pbr.y",
    );
    patch(
        &mut scene,
        "let use_normal_map = in.pbr.w > 0.5;",
        "let use_normal_map = route_relief_enabled(in.pbr.w);",
    );
    patch(
        &mut scene,
        "let v = normalize(camera.camera_pos.xyz - in.world_pos);\n    let ndotl",
        "let v = normalize(camera.camera_pos.xyz - in.world_pos);\n    let wet_route = route_wet_rock(in.pbr.w, metallic);\n    if (wet_route) {\n        let surface = route_wet_surface(albedo, roughness, geo_n, n, v);\n        n = surface.n;\n        roughness = surface.roughness;\n        albedo = surface.reflected;\n    }\n    let wetness = route_wetness(in.pbr.w, camera.weather.z);\n    if (wetness > 0.0) {\n        let film = route_rain_film(in.local_pos, in.world_pos, geo_n, n, in.pbr.w, wetness, camera.weather.x, roughness);\n        n = film.n;\n        roughness = mix(roughness, film.roughness, film.cover);\n        albedo *= film.grain;\n        albedo *= mix(1.0, 0.62, wetness * (1.0 - metallic) * smoothstep(0.25, 0.7, roughness));\n    }\n    let snow_footprint = max(length(dx), length(dy));\n    let snow = snow_layer(in.world_pos, geo_n, n, u32(in.pbr.w + 0.5), snow_footprint);\n    if (snow.cover > 0.0) {\n        n = normalize(mix(n, snow.n, snow.cover));\n        albedo = mix(albedo, snow.albedo, snow.cover);\n        roughness = mix(roughness, snow.roughness, snow.cover);\n        if ((u32(in.pbr.w + 0.5) & 128u) != 0u) { albedo *= mix(vec3f(1.0), vec3f(0.80, 0.86, 0.93), saturate(in.uv.x)); }\n        metallic *= 1.0 - snow.cover;\n    }\n    let ndotl",
    );
    patch(
        &mut scene,
        "if (!is_ground) {\n        // Subtle architectural edge bevel",
        "if (!is_ground && !wet_route) {\n        // Subtle architectural edge bevel",
    );
    // Receiver-plane derivatives are evaluated above all divergent control
    // flow. Remove the approximate AABB shadow multiplier for real direct sun.
    patch(
        &mut scene,
        "let map_shadow = sample_shadow_pcss(in.light_clip_pos, ndotl);",
        "let map_shadow = transport_sun_shadow(in.light_clip_pos, camera.light_view_proj, cross(dx, dy), camera.sun_dir.w);",
    );
    patch(
        &mut scene,
        "var box_shadow = 1.0;\n    let box_count_main = i32(camera.debug_flags.z + 0.5);\n    if (ndotl > 0.001 && box_count_main > 0) {\n        box_shadow = trace_box_shadow_soft(in.world_pos + geo_n * 0.035, l, -1, 12);\n    }\n    let shadow = min(map_shadow, box_shadow);",
        "let shadow = map_shadow;",
    );
    // Keep indirect specular and direct GGX exactly once. Optional baked
    // transport is a replacement for diffuse ambient, not an additive GI term.
    if probes {
        patch(
            &mut scene,
            "let ambient = compute_shadow_ambient(\n        camera.ambient_color.rgb,\n        sky_fill,\n        shadow,\n        ndotl,\n        hemi,\n        mat_ao * contact_ao,\n    );",
            "var ambient = compute_shadow_ambient(camera.ambient_color.rgb, sky_fill, shadow, ndotl, hemi, mat_ao * contact_ao);\n    if (camera.sky_color.w > 0.0) {\n        let fallback = compute_shadow_ambient(camera.ambient_color.rgb, sky_fill, shadow, ndotl, hemi, 1.0);\n        let solved = transport_diffuse(in.world_pos, geo_n, n, fallback) * mat_ao * contact_ao;\n        ambient = mix(ambient, solved, clamp(camera.sky_color.w, 0.0, 1.0));\n        // A surface that receives little sky light does not mirror an open sky either.\n        let luma = vec3f(0.2126, 0.7152, 0.0722);\n        let seen = saturate(dot(solved, luma) / max(dot(fallback, luma) * mat_ao * contact_ao, 1e-5));\n        env_radiance *= mix(1.0, seen, clamp(camera.sky_color.w, 0.0, 1.0));\n    }",
        );
    }
    patch(
        &mut scene,
        "    lit += glow;\n",
        "    lit += glow * (1.0 - snow.cover);\n    if (snow.cover > 0.0) {\n        let inner = snow_scatter(n, l, direct_shadow) * snow.albedo / 3.14159265;\n        let glint = snow_glitter(in.world_pos, n, v, l, snow_footprint) * direct_shadow;\n        lit += snow.cover * camera.sun_color.rgb * (inner + vec3f(2.6 * glint));\n    }\n",
    );
    // The ambient term is tuned for dark materials. On snow it would hide the low sun.
    patch(
        &mut scene,
        "let diffuse_indirect = base_color * ambient * (1.0 - metallic);",
        "let diffuse_indirect = base_color * ambient * (1.0 - metallic) * mix(vec3f(1.0), vec3f(0.55, 0.53, 0.53), snow.cover);",
    );
    patch(
        &mut scene,
        "let direct_shadow = min(shadow, surface_direct_contact_visibility(in.world_pos, dx, dy));",
        "let direct_shadow = min(shadow, surface_direct_contact_visibility(in.world_pos, dx, dy)) * mix(1.0, snow.shade, snow.cover);",
    );
    // Physical aerial perspective replaces the legacy distance fog. Real
    // meshes do not fade into the sky based on an arbitrary horizontal radius.
    patch(
        &mut scene,
        "let dist = length(camera.camera_pos.xyz - in.world_pos);\n    let dist_fog = clamp((dist - 12.0) / 46.0, 0.0, 1.0);\n    var ground_edge_fade = 0.0;\n    if (is_ground) {\n        ground_edge_fade = smoothstep(8.5, 22.0, length(in.world_pos.xz));\n    }\n    let fog = max(dist_fog * dist_fog, ground_edge_fade);\n    var final_rgb = mix(lit, horizon_col, fog);",
        "var final_rgb = cairn_aerial_perspective(lit, in.world_pos, 0.0);",
    );
    for extension in [
        include_str!("experimental_materials/natural.wgsl"),
        include_str!("natural_route.wgsl"),
        include_str!("snow.wgsl"),
        include_str!("experimental_atmosphere/atmosphere.wgsl"),
        include_str!("experimental_atmosphere/surface.wgsl"),
        include_str!("experimental_transport/sun.wgsl"),
    ] {
        scene.push('\n');
        scene.push_str(extension);
    }
    patch(
        &mut scene,
        "let visibility = ca_path_visibility(eye, delta, d);",
        "air.mist = 1.0 - camera.bounce_color[0].w;\n    let visibility = ca_path_visibility(eye, delta, d);",
    );
    if probes {
        scene.push('\n');
        scene.push_str(include_str!("experimental_transport/transport.wgsl"));
    }
    scene
}

/// Full forward shader when the reserved cascade receiver is bound. The
/// old single-map path remains usable if a camera/atlas fit is unavailable.
pub fn runtime_source(probes: bool, local: bool) -> String {
    let mut scene = source(probes);
    scene.push_str(include_str!("tiled_lights.wgsl"));
    patch(
        &mut scene,
        "var lit = sunlight + diffuse_indirect + ibl_spec;",
        "var lit = sunlight + diffuse_indirect + ibl_spec + tiled_lighting(in.world_pos,n,v,base_color,metallic,roughness);",
    );
    patch(
        &mut scene,
        "let map_shadow = transport_sun_shadow(in.light_clip_pos, camera.light_view_proj, cross(dx, dy), camera.sun_dir.w);",
        "let map_shadow = scene_sun_shadow(in.world_pos,in.light_clip_pos,cross(dx,dy),camera.sun_dir.w);",
    );
    if local {
        patch(
            &mut scene,
            "let incoming = pl_col * (pl_intensity * punctual_attenuation(d2, pl_range));",
            "let incoming = pl_col * (pl_intensity * punctual_attenuation(d2, pl_range) * local_shadow_factor(u32(i), -to_light, geo_n, shadow_sampler));",
        );
        patch(
            &mut scene,
            "let atten = punctual_attenuation(d2, pl_range) * camera.point_light_color[i].w;",
            "let atten = punctual_attenuation(d2, pl_range) * camera.point_light_color[i].w * local_light_cone(u32(i), -to_l);",
        );
        scene.push_str(crate::next_51_local_light_shadow::RECEIVER_WGSL);
    }
    scene.push_str(include_str!("next_05_cascade_shadow/cascade.wgsl"));
    scene.push_str("\nfn scene_sun_shadow(p:vec3f,clip:vec4f,geo:vec3f,angle:f32)->f32 { if(csm.eye_count.w > 0.0){return csm_shadow(p,geo,angle);} return transport_sun_shadow(clip,camera.light_view_proj,geo,angle); }\n");
    scene
}

/// Atmosphere sky in linear HDR for Shaded mode. Debug modes bypass the final
/// HDR resolve, so those retain their original per-shader display mapping.
pub fn sky_source() -> String {
    let mut sky = include_str!("experimental_atmosphere/sky.wgsl").replace("\r\n", "\n");
    patch(
        &mut sky,
        "    sky_color: vec4f,",
        "    sky_color: vec4f,\n    debug_flags: vec4f,",
    );
    patch(
        &mut sky,
        "    // Match the current scene's single tone map into an sRGB render target.",
        "    if camera.debug_flags.x < 0.5 { return vec4f(hdr, 1.0); }\n    // Debug passes bypass the scene-wide resolve.",
    );
    format!(
        "{}\n{}",
        include_str!("experimental_atmosphere/atmosphere.wgsl"),
        sky
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn production_sources_validate_and_probe_binding_is_conditional() {
        let validate = |s: &str| {
            let m = naga::front::wgsl::parse_str(s)
                .unwrap_or_else(|e| panic!("{}", e.emit_to_string(s)));
            naga::valid::Validator::new(
                naga::valid::ValidationFlags::all(),
                naga::valid::Capabilities::all(),
            )
            .validate(&m)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(s)));
            m
        };
        for enabled in [false, true] {
            let shader = source(enabled);
            let m = validate(&shader);
            assert_eq!(
                enabled,
                m.global_variables.iter().any(|(_, g)| g
                    .binding
                    .as_ref()
                    .is_some_and(|b| b.group == 1 && b.binding == 2))
            );
            assert!(shader.contains("let wet_route = route_wet_rock"));
            assert!(shader.contains("let shadow = map_shadow;"));
            assert!(shader.contains("var final_rgb = cairn_aerial_perspective"));
        }
        for probe in [false, true] {
            for local in [false, true] {
                validate(&runtime_source(probe, local));
            }
        }
        validate(&sky_source());
    }
}
