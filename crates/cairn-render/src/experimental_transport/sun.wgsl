// Directional sun PCSS. Append to Cairn's shader.wgsl to reuse the shadow_map
// and shadow_sampler globals. The comparison sampler is linear LessEqual.
// Pair every disk sample with its antipode for an exactly centered footprint.
const TRANSPORT_HALF_DISK = array<vec2<f32>, 8>(
    vec2<f32>(0.2500000, 0.0000000),
    vec2<f32>(-0.3192901, 0.2924959),
    vec2<f32>(0.0488725, -0.5568765),
    vec2<f32>(0.4024445, 0.5249176),
    vec2<f32>(-0.7385351, -0.1306365),
    vec2<f32>(0.6996049, -0.4450314),
    vec2<f32>(-0.2340042, 0.8704838),
    vec2<f32>(-0.4462713, -0.8592682),
);

struct TransportReceiver {
    center: vec2<f32>,
    dims: vec2<f32>,
    slope: vec2<f32>,
    z: f32,
    bias: f32,
}

// Interpolate blocker mass and distance separately. Filtering depths before
// classifying blockers would create phantom geometry at silhouettes.
fn transport_blockers(r: TransportReceiver, offset: vec2<f32>) -> vec2<f32> {
    let q = r.center + offset - 0.5;
    let ij = floor(q);
    let f = fract(q);
    var accum = vec2<f32>(0.0);
    for (var i = 0u; i < 4u; i++) {
        let bits = vec2<u32>(i & 1u, i >> 1u);
        let coord = ij + vec2<f32>(bits);
        if (any(coord < vec2<f32>(0.0)) || any(coord >= r.dims)) { continue; }
        let depth = textureLoad(shadow_map, vec2<i32>(coord), 0);
        let receiver = r.z + dot(r.slope, coord + 0.5 - r.center);
        let gap = receiver - depth;
        if (depth < 1.0 && gap > r.bias) {
            let w = select(1.0 - f, f, bits != vec2<u32>(0u));
            let confidence = smoothstep(r.bias, 2.0 * r.bias, gap);
            accum += vec2<f32>(gap, 1.0) * (w.x * w.y * confidence);
        }
    }
    return accum;
}

fn transport_pcf(r: TransportReceiver, offset: vec2<f32>) -> f32 {
    let uv = (r.center + offset) / r.dims;
    let reference = clamp(r.z + dot(r.slope, offset) - r.bias, 0.0, 1.0);
    return textureSampleCompareLevel(shadow_map, shadow_sampler, uv, reference);
}

// World-space gap = normalized depth gap / length(world_to_clip.row_z).
// A directional disk's penumbra radius is gap * tan(angular_radius).
// The map's resolution and orthographic coverage determine each texel's size.
fn transport_sun_shadow(clip: vec4<f32>, world_to_clip: mat4x4<f32>,
                        plane_normal: vec3<f32>, angular_radius: f32) -> f32 {
    if (clip.w <= 0.0) { return 1.0; }
    let ndc = clip.xyz / clip.w;
    let uv = ndc.xy * vec2<f32>(0.5, -0.5) + 0.5;
    let dims = vec2<f32>(textureDimensions(shadow_map));
    let edge = min(uv, 1.0 - uv) * dims;
    let margin = min(edge.x, edge.y);
    if (margin <= 0.0 || ndc.z <= 0.0 || ndc.z >= 1.0) { return 1.0; }

    let rows = transpose(world_to_clip);
    let sx = length(rows[0].xyz);
    let sy = length(rows[1].xyz);
    let sz = length(rows[2].xyz);
    if (min(sx, min(sy, sz)) <= 0.0) { return 1.0; }
    let depth_per_texel = (2.0 * sz) / (dims * vec2<f32>(sx, sy));

    // Project the actual triangle plane, independent of normal maps or view
    // distance. Both orientations of the normal describe the same plane.
    var slope = vec2<f32>(0.0);
    let n2 = dot(plane_normal, plane_normal);
    if (n2 > 1e-24) {
        let n = plane_normal * inverseSqrt(n2);
        let nz = dot(n, rows[2].xyz) / sz;
        let den = select(-1.0, 1.0, nz >= 0.0) * max(abs(nz), 0.12);
        let xy = vec2<f32>(-dot(n, rows[0].xyz) / sx, dot(n, rows[1].xyz) / sy);
        slope = depth_per_texel * xy / den;
    }
    let bias = 0.12 * max(depth_per_texel.x, depth_per_texel.y) + 0.5 * (abs(slope.x) + abs(slope.y));
    let r = TransportReceiver(uv * dims, dims, slope, ndc.z, bias);
    let spread = tan(clamp(angular_radius, 0.0, 0.1)) / depth_per_texel;
    let reach = min(vec2<f32>(12.0), ndc.z * spread);
    let fade = smoothstep(0.0, 1.0 + max(reach.x, reach.y), margin);
    let center = transport_pcf(r, vec2<f32>(0.0));
    if (max(reach.x, reach.y) < 0.25) { return mix(1.0, center, fade); }

    // Five bilinear footprints. A mandatory center footprint preserves
    // even a sub-texel caster that a sparse, wide search could skip.
    var blockers = transport_blockers(r, vec2<f32>(0.0));
    let x = vec2<f32>(reach.x, 0.0);
    let y = vec2<f32>(0.0, reach.y);
    blockers += transport_blockers(r, x) + transport_blockers(r, -x);
    blockers += transport_blockers(r, y) + transport_blockers(r, -y);
    if (blockers.y <= 0.0) { return mix(1.0, center, fade); }

    let radius = min(reach, spread * (blockers.x / blockers.y));
    let blend = smoothstep(0.25, 0.95, max(radius.x, radius.y))
              * smoothstep(0.0, 0.2, blockers.y);
    if (blend <= 0.0) { return mix(1.0, center, fade); }
    var sum = 0.0;
    for (var i = 0u; i < 8u; i++) {
        let offset = TRANSPORT_HALF_DISK[i] * radius;
        sum += transport_pcf(r, offset) + transport_pcf(r, -offset);
    }
    return mix(1.0, mix(center, sum / 16.0, blend), fade);
}
