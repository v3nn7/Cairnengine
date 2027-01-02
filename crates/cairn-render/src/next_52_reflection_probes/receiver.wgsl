@group(1) @binding(10) var<uniform> rp52: Rp52Params;
@group(1) @binding(11) var rp52_maps: texture_cube_array<f32>;
@group(1) @binding(12) var rp52_sampler: sampler;

// Share of the last lookup that came from captures.
var<private> rp52_covered: f32;

// Karis, "Physically Based Shading on Mobile": directional albedo of GGX.
fn rp52_response(f0: vec3f, roughness: f32, ndotv: f32) -> vec3f {
    let r = roughness * vec4f(-1.0, -0.0275, -0.572, 0.022) + vec4f(1.0, 0.0425, 1.04, -0.04);
    let a = min(r.x * r.x, exp2(-9.28 * ndotv)) * r.x + r.y;
    return f0 * (-1.04 * a + r.z) + 1.04 * a + r.w;
}

fn rp52_min3(v: vec3f) -> f32 {
    return min(v.x, min(v.y, v.z));
}

// Only an interior point can contribute. Take the nearest positive exit
// plane, then look up the hit from the actual (possibly off-centre) capture.
fn rp52_project(low: vec3f, high: vec3f, offset: vec3f, ray: vec3f) -> vec3f {
    var t = 3.402823e38;
    for (var axis = 0u; axis < 3u; axis++) {
        if (ray[axis] > 0.0) { t = min(t, high[axis] / ray[axis]); }
        if (ray[axis] < 0.0) { t = min(t, -low[axis] / ray[axis]); }
    }
    let hit = offset + ray * t;
    if (dot(hit, hit) <= 1e-20) { return ray; }
    return normalize(hit);
}

fn rp52_environment(world: vec3f, outgoing: vec3f, roughness: f32, original: vec3f) -> vec3f {
    if (dot(outgoing, outgoing) <= 1e-20) { return original; }
    let ray = normalize(outgoing);
    var sum = vec3f(0.0);
    var coverage = 0.0;
    for (var i = 0u; i < rp52.counts.x; i++) {
        let p = rp52.records[i];
        let offset = world - p.origin_radius.xyz;
        var clearance = p.origin_radius.w - length(offset);
        if (clearance <= 0.0 || all(p.gain_lod.xyz == vec3f(0.0))) { continue; }
        var direction = ray;
        if (p.upper_box.w > 0.0) {
            let low = world - p.lower_fade.xyz;
            let high = p.upper_box.xyz - world;
            clearance = min(clearance, rp52_min3(min(low, high)));
            if (clearance <= 0.0) { continue; }
            direction = rp52_project(low, high, offset, ray);
        }
        var weight = 1.0;
        if (p.lower_fade.w > 0.0) {
            weight = smoothstep(0.0, p.lower_fade.w, clearance);
        }
        let lod = saturate(roughness) * p.gain_lod.w;
        let rgb = textureSampleLevel(rp52_maps, rp52_sampler, direction, i32(i), lod).rgb;
        sum += clamp(rgb * p.gain_lod.xyz, vec3f(0.0), vec3f(65504.0)) * weight;
        coverage += weight;
    }
    rp52_covered = min(coverage, 1.0);
    return original * max(1.0 - coverage, 0.0) + sum / max(coverage, 1.0);
}
