// Only the direct term of the matching local light gets this multiplier.
// Distance attenuation remains in punctual_attenuation in the forward shader.
struct LlsFace {
    right: vec4<f32>,
    down: vec4<f32>,
    axis: vec4<f32>, // direction, texel width per unit of axial distance
    rect: vec4<f32>, // origin and span of the rasterized interior
};

struct LlsLight {
    lens: vec4<f32>, // near, far/range, emitter radius, inverse atlas edge
    mode: vec4<f32>, // outer cosine (-1 for point), inner cosine, filter taps (-1 if cold), tan(half FOV)
    faces: array<LlsFace, 6>,
};

@group(1) @binding(8) var lls_atlas: texture_depth_2d;
@group(1) @binding(9) var<uniform> lls_lights: array<LlsLight, 4>;

const LLS_DISK = array<vec2<f32>, 16>(
    vec2<f32>(0.250000, 0.000000),
    vec2<f32>(-0.319290, 0.292496),
    vec2<f32>(0.048872, -0.556877),
    vec2<f32>(0.402444, 0.524918),
    vec2<f32>(-0.738535, -0.130636),
    vec2<f32>(0.699605, -0.445031),
    vec2<f32>(-0.234004, 0.870484),
    vec2<f32>(-0.446271, -0.859268),
    vec2<f32>(0.090589, 0.233010),
    vec2<f32>(-0.388315, -0.191603),
    vec2<f32>(0.536740, -0.156237),
    vec2<f32>(-0.343415, 0.565302),
    vec2<f32>(-0.145856, -0.735681),
    vec2<f32>(0.668294, 0.490799),
    vec2<f32>(-0.896118, 0.097326),
    vec2<f32>(0.639162, -0.727305)
);

fn lls_face(slot: u32, ray: vec3<f32>) -> u32 {
    if (lls_lights[slot].mode.x >= 0.0) { return 0u; }
    let a = abs(ray);
    if (a.x >= max(a.y, a.z)) { return select(1u, 0u, ray.x >= 0.0); }
    if (a.y >= a.z) { return select(3u, 2u, ray.y >= 0.0); }
    return select(5u, 4u, ray.z >= 0.0);
}

// Re-select a cube face for each offset ray. Clamp the comparison footprint
// half a texel inside THAT face, including at a cube corner or a spot edge.
fn lls_project(slot: u32, ray: vec3<f32>) -> vec3<f32> {
    let face = lls_lights[slot].faces[lls_face(slot, ray)];
    let axial = max(dot(face.axis.xyz, ray), 1e-5);
    let xy = vec2<f32>(dot(face.right.xyz, ray), dot(face.down.xyz, ray));
    let in_tile = (xy * (0.5 / axial) + 0.5) * face.rect.zw;
    let half_texel = vec2<f32>(0.5 * lls_lights[slot].lens.w);
    let uv = face.rect.xy + clamp(in_tile, half_texel, face.rect.zw - half_texel);
    return vec3<f32>(uv, axial);
}

struct LlsReceiver {
    plane: vec3<f32>,
    distance: f32,
    near: f32,
    far: f32,
    bias: f32,
};

// Intersect this ray with the geometric receiver plane. The bound limits
// grazing-angle amplification. Bias is relative to local texel size.
fn lls_reference(r: LlsReceiver, ray: vec3<f32>, axial: f32) -> f32 {
    let scale = 1.0 / clamp(dot(r.plane, ray), 0.75, 1.25);
    let z = max(r.near, axial * r.distance * (scale - r.bias));
    return r.far / (r.far - r.near) * (1.0 - r.near / z);
}

// Cone-only path for low-cost secondary hits. A cold atlas still respects it.
fn local_light_cone(slot: u32, from_light: vec3<f32>) -> f32 {
    if (slot >= 4u) { return 1.0; }
    let range = lls_lights[slot].lens.y;
    let d2 = dot(from_light, from_light);
    if (d2 >= range * range || d2 < 1e-12) { return 0.0; }
    let mode = lls_lights[slot].mode;
    if (mode.x < 0.0) { return 1.0; }
    let axis = lls_lights[slot].faces[0].axis.xyz;
    return smoothstep(mode.x, mode.y, dot(from_light, axis) * inverseSqrt(d2));
}

// from_light = receiver position - light position. Supply a unit geometric
// normal and the existing linear LessEqual sampler. No implicit derivatives.
fn local_shadow_factor(slot: u32, from_light: vec3<f32>, normal: vec3<f32>,
                       cmp: sampler_comparison) -> f32 {
    if (slot >= 4u) { return 1.0; }
    let cone = local_light_cone(slot, from_light);
    let mode = lls_lights[slot].mode;
    if (cone <= 0.0 || mode.z < 0.0) { return cone; }

    let lens = lls_lights[slot].lens;
    let d = length(from_light);
    let dir = from_light / d;
    let nl = clamp(dot(normal, -dir), 0.0, 1.0);
    if (nl <= 0.0) { return 0.0; }
    let center = lls_project(slot, dir);
    if (center.z * d <= lens.x) { return cone; }
    let face = lls_lights[slot].faces[lls_face(slot, dir)];
    let texel = center.z * face.axis.w;
    // Bound depth variation across the four comparison texels in the
    // current projection. A face-parallel plane needs only precision bias.
    let gradient = abs(dot(normal, face.right.xyz)) + abs(dot(normal, face.down.xyz));
    let slope = gradient * mode.w / max(nl, 0.12);
    let bias = min(0.035, texel * (0.075 + 1.08 * slope));
    let r = LlsReceiver(-normal / nl, d, lens.x, lens.y, bias);
    let reference = lls_reference(r, dir, center.z);
    let taps = u32(mode.z);
    if (taps == 0u || lens.z <= 0.0) {
        return cone * textureSampleCompareLevel(lls_atlas, cmp, center.xy, reference);
    }

    // Rays are expressed on a unit plane perpendicular to the center ray.
    // Their offsets therefore have the same angular scale on adjacent faces.
    let seed = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(0.0, 0.0, 1.0), abs(dir.y) > 0.99);
    let tangent = normalize(cross(seed, dir));
    let basis = mat2x3<f32>(tangent, cross(dir, tangent));
    let cap = select(8.0, 14.0, taps == 16u) * texel;
    let search = min(cap, 2.5 * lens.z / d);
    var sum = 0.0;
    var count = 0.0;
    // The center is essential for thin occluders and near-contact silhouettes.
    for (var k = 0u; k <= taps / 2u; k++) {
        var ray = dir;
        var coord = center;
        if (k > 0u) {
            ray = dir + basis * (LLS_DISK[k - 1u] * search);
            coord = lls_project(slot, ray);
        }
        let depth = textureLoad(lls_atlas, vec2<i32>(coord.xy / lens.w), 0);
        if (depth < lls_reference(r, ray, coord.z)) {
            // Undo [0,1] perspective depth, then convert from this face's
            // axial distance to distance along the common center direction.
            let z = lens.x * lens.y / (lens.y - depth * (lens.y - lens.x));
            sum += z / coord.z;
            count += 1.0;
        }
    }
    let blocker = max(lens.x, sum / max(count, 1.0));
    // World penumbra radius R * (receiver - blocker) / blocker, divided
    // by receiver distance to give its angular radius in the sample plane.
    let width = min(cap, lens.z * max(d - blocker, 0.0) / (blocker * d));
    if (count == 0.0 || width <= 0.35 * texel) {
        return cone * textureSampleCompareLevel(lls_atlas, cmp, center.xy, reference);
    }

    // Rotate in subtexels of the light map. This breaks up concentric
    // bands without changing the kernel when only the camera moves.
    let cell = floor((center.xy - face.rect.xy) * (4.0 / lens.w));
    let angle = 6.2831853 * fract(52.982 * fract(dot(cell, vec2<f32>(0.06711, 0.00584))));
    let sc = vec2<f32>(cos(angle), sin(angle));
    let rotation = mat2x2<f32>(sc, vec2<f32>(-sc.y, sc.x));
    let disk = basis * rotation;
    var visibility = 0.0;
    for (var k = 0u; k < taps; k++) {
        let ray = dir + disk * (LLS_DISK[k] * width);
        let coord = lls_project(slot, ray);
        visibility += textureSampleCompareLevel(lls_atlas, cmp, coord.xy, lls_reference(r, ray, coord.z));
    }
    return cone * visibility / f32(taps);
}
