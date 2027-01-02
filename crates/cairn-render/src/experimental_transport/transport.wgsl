// Append to the forward shader. No entry point or screen-space inputs.
struct TransportProbe {
    faces: array<vec4<f32>, 6>,
    depth: array<u32, 64>,
}

struct TransportGrid {
    origin_step: vec4<f32>,
    dimensions_count: vec4<u32>,
    probes: array<TransportProbe>,
}

@group(1) @binding(2) var<storage, read> transport_grid: TransportGrid;

fn transport_visibility_tap(id: u32, coord: vec2<i32>, distance: f32) -> f32 {
    // Each crossed octahedral edge reflects the other coordinate. Apply
    // both reflections at corners so all four copies of -Z agree.
    var p = coord;
    if (p.x < 0 || p.x > 7) {
        p = vec2<i32>(clamp(p.x, 0, 7), 7 - p.y);
    }
    if (p.y < 0 || p.y > 7) {
        p = vec2<i32>(7 - p.x, clamp(p.y, 0, 7));
    }
    let bits = transport_grid.probes[id].depth[u32(p.x + 8 * p.y)];
    let stats = unpack2x16unorm(bits);
    // One-sided Chebyshev bound, compressed to suppress light bleeding.
    // Mean and sigma use a two-cell range. One percent of a cell is
    // allowed for depth quantization and discretization near a surface.
    let delta = max(0.0, distance - stats.x - 0.005);
    let variance = max(0.000025, stats.y * stats.y);
    let v = variance / (variance + delta * delta);
    return v * v * v;
}

fn transport_visibility(id: u32, probe_to_receiver: vec3<f32>) -> f32 {
    let d = length(probe_to_receiver);
    if (d < 0.0001) { return 1.0; }
    let oct = probe_to_receiver / dot(abs(probe_to_receiver), vec3<f32>(1.0));
    var xy = oct.xy;
    if (oct.z < 0.0) {
        let signs = select(vec2<f32>(-1.0), vec2<f32>(1.0), xy >= vec2<f32>(0.0));
        xy = (1.0 - abs(xy.yx)) * signs;
    }
    let texel = xy * 4.0 + 3.5;
    let ij = vec2<i32>(floor(texel));
    let f = fract(texel);
    // Filter probabilities, not moments. Interpolating depths first would
    // produce spurious variance where a near wall meets open sky.
    let a = transport_visibility_tap(id, ij, 0.5 * d);
    let b = transport_visibility_tap(id, ij + vec2<i32>(1, 0), 0.5 * d);
    let c = transport_visibility_tap(id, ij + vec2<i32>(0, 1), 0.5 * d);
    let e = transport_visibility_tap(id, ij + vec2<i32>(1, 1), 0.5 * d);
    return mix(mix(a, b, f.x), mix(c, e, f.x), f.y);
}

fn transport_unit(n: vec3<f32>, fallback: vec3<f32>) -> vec3<f32> {
    let length_sq = dot(n, n);
    if (length_sq < 1e-10) { return fallback; }
    return n * inverseSqrt(length_sq);
}

// Returns linear diffuse E / pi, before receiver albedo, metalness and AO.
fn transport_diffuse(world_pos: vec3<f32>, geo_n: vec3<f32>, shading_n: vec3<f32>,
                     fallback: vec3<f32>) -> vec3<f32> {
    let dims = transport_grid.dimensions_count.xyz;
    let step = transport_grid.origin_step.w;
    if (any(dims < vec3<u32>(2u)) || step <= 0.0 ||
        transport_grid.dimensions_count.w > arrayLength(&transport_grid.probes)) {
        return fallback;
    }
    let pos = (world_pos - transport_grid.origin_step.xyz) / step;
    let edge = min(pos, vec3<f32>(dims - vec3<u32>(1u)) - pos);
    let border = min(edge.x, min(edge.y, edge.z));
    if (border <= 0.0) { return fallback; }

    let geo = transport_unit(geo_n, vec3<f32>(0.0, 1.0, 0.0));
    let n = transport_unit(shading_n, geo);
    let face = select(vec3<u32>(1u, 3u, 5u), vec3<u32>(0u, 2u, 4u), n >= vec3<f32>(0.0));
    let cell = min(vec3<u32>(floor(pos)), dims - vec3<u32>(2u));
    let t = pos - vec3<f32>(cell);
    var rgb = vec3<f32>(0.0);
    var support = 0.0;
    var possible = 0.0;
    var visible = 0.0;

    for (var corner = 0u; corner < 8u; corner++) {
        let bits = vec3<u32>(corner, corner >> 1u, corner >> 2u) & vec3<u32>(1u);
        let p = cell + bits;
        let id = p.x + dims.x * (p.y + dims.y * p.z);
        let w = select(1.0 - t, t, bits != vec3<u32>(0u));
        let spatial = w.x * w.y * w.z;
        if (spatial <= 0.0 || transport_grid.probes[id].faces[0].w < 0.5) {
            continue;
        }

        // Bias visibility with the geometric normal only. A moving normal
        // map must never push the sample through the receiver's wall.
        let delta = pos - vec3<f32>(p);
        let facing = 0.5 - 0.5 * dot(geo, delta) * inverseSqrt(max(dot(delta, delta), 0.01));
        // Probes behind a wall are marked by a low value and hardly count.
        let open = 2.0 * transport_grid.probes[id].faces[0].w - 1.0;
        let base = spatial * open * (0.05 + 0.95 * facing * facing);
        let weight = base * transport_visibility(id, delta + 0.04 * geo);
        support += spatial;
        possible += base;
        visible += weight;
        let x = transport_grid.probes[id].faces[face.x].rgb;
        let y = transport_grid.probes[id].faces[face.y].rgb;
        let z = transport_grid.probes[id].faces[face.z].rgb;
        rgb += weight * (x * n.x * n.x + y * n.y * n.y + z * n.z * n.z);
    }
    if (possible <= 0.0) { return fallback; }
    // Retain darkness when all valid probes are blocked. Normalizing by a
    // vanishing weight would recover the full brightness of a hidden probe.
    let diffuse = rgb / max(visible, 0.05 * possible);
    let coverage = smoothstep(0.0, 0.5, border) * smoothstep(0.0, 0.5, support);
    return mix(fallback, diffuse, coverage);
}
