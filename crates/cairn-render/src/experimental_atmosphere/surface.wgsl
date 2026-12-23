// Uses the scene's existing camera, shadow_map and comparison sampler.
// The optional three samples only affect direct light scattered in the air.
override CA_SHAFTS: bool = false;

fn ca_light_visibility(ndc: vec3f) -> f32 {
    let uv = vec2f(0.5 + 0.5 * ndc.x, 0.5 - 0.5 * ndc.y);
    let bound = max(max(abs(ndc.x), abs(ndc.y)), abs(2.0 * ndc.z - 1.0));
    if (bound >= 1.0) {
        return 1.0;
    }
    let lit = textureSampleCompareLevel(shadow_map, shadow_sampler, uv, ndc.z - 0.00045);
    return mix(lit, 1.0, smoothstep(0.85, 1.0, bound));
}

fn ca_path_visibility(eye: vec3f, delta: vec3f, d: f32) -> f32 {
    if (!CA_SHAFTS || d < 0.01) {
        return 1.0;
    }
    // Cairn's directional shadow projection is orthographic. Integrate only
    // the near stretch covered by it, so trunks do not darken distant haze.
    let reach = min(d, 24.0);
    let origin = (camera.light_view_proj * vec4f(eye, 1.0)).xyz;
    let span = (camera.light_view_proj * vec4f(delta * (reach / d), 0.0)).xyz;
    let visibility = (ca_light_visibility(origin + span * (1.0 / 6.0)) +
                      ca_light_visibility(origin + span * 0.5) +
                      ca_light_visibility(origin + span * (5.0 / 6.0))) / 3.0;
    return mix(1.0, visibility, reach / d);
}

// Call before the scene's tone map. edge_fade is the existing editor plane
// boundary fade only. Real terrain, imported meshes and foliage pass zero.
fn cairn_aerial_perspective(lit: vec3f, world_pos: vec3f, edge_fade: f32) -> vec3f {
    let eye = camera.camera_pos.xyz;
    let delta = world_pos - eye;
    let d = length(delta);
    let ray = ca_unit(delta);
    let air = ca_air(eye.y, camera.sun_dir.xyz, camera.sun_color.rgb,
                     camera.sky_color.rgb, camera.ambient_color.rgb);
    let visibility = ca_path_visibility(eye, delta, d);
    let path = ca_transport(air, ray, d, visibility, false);
    let color = ca_composite(path, lit);
    if (edge_fade > 0.0) {
        return mix(color, ca_sky(air, ray, 0.0), min(edge_fade, 1.0));
    }
    return color;
}
