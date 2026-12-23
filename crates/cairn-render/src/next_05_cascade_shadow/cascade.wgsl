// Append once with experimental_transport/sun.wgsl to Cairn's forward shader.
// The atlas uses the existing depth_2d shadow_map and comparison sampler.
struct CsmUniform {
    world_to_atlas: array<mat4x4<f32>, 4>,
    safe_uv: array<vec4<f32>, 4>,
    splits: vec4<f32>,
    blend_start: vec4<f32>,
    forward_near: vec4<f32>,
    eye_count: vec4<f32>,
}

@group(1) @binding(3) var<uniform> csm: CsmUniform;

fn csm_sample(index: u32, position: vec3<f32>, plane_normal: vec3<f32>, sun_radius: f32) -> f32 {
    let transform = csm.world_to_atlas[index];
    let clip = transform * vec4<f32>(position, 1.0);
    // Orthographic projection has w = 1. Reject off-frustum receivers
    // before the blocker search can reach an unrelated tile.
    let uv = clip.xy * vec2<f32>(0.5, -0.5) + 0.5;
    let bounds = csm.safe_uv[index];
    if (any(uv < bounds.xy) || any(uv > bounds.zw)) { return 1.0; }
    return transport_sun_shadow(clip, transform, plane_normal, sun_radius);
}

// Pass cross(dpdx(world_pos), dpdy(world_pos)) computed before branching.
// Compare and filter independently, then interpolate visibility only.
fn csm_shadow(position: vec3<f32>, plane_normal: vec3<f32>, sun_radius: f32) -> f32 {
    let count = min(u32(csm.eye_count.w), 4u);
    let depth = dot(position - csm.eye_count.xyz, csm.forward_near.xyz);
    if (count == 0u || depth < csm.forward_near.w) { return 1.0; }

    for (var i = 0u; i < count; i++) {
        let end = csm.splits[i];
        if (depth > end) { continue; }
        let start = csm.blend_start[i];
        let current = csm_sample(i, position, plane_normal, sun_radius);
        if (depth <= start || start >= end) { return current; }

        var next = 1.0;
        if (i + 1u < count) {
            next = csm_sample(i + 1u, position, plane_normal, sun_radius);
        }
        return mix(current, next, smoothstep(start, end, depth));
    }
    return 1.0;
}
