// Unidirectional path tracer with sun and lamp sampling. Appended to frame.wgsl and the
// atmosphere of the forward renderer.
struct Node {
    low: vec3f, first: u32,
    high: vec3f, count: u32,
    low_b: vec3f, first_b: u32,
    high_b: vec3f, count_b: u32,
}
struct Triangle { corner: array<f32, 3>, edge_a: array<f32, 3>, edge_b: array<f32, 3> }
struct Shading { uv: array<vec2f, 3>, normals: array<u32, 3>, material: u32 }
struct Material {
    base: vec4f,
    emission: vec4f, // w: alpha cutoff, negative blends
    sheet: vec4f,
    roughness: f32, metallic: f32, normal_scale: f32, wrap: u32,
    maps: vec4u,
}
struct Lamp {
    position: vec4f, // w: range
    power: vec4f,    // w: 1 for spotlights
    axis: vec4f,
}

@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var<storage, read> nodes: array<Node>;
@group(0) @binding(2) var<storage, read> triangles: array<Triangle>;
@group(0) @binding(3) var<storage, read> shading: array<Shading>;
@group(0) @binding(4) var<storage, read> materials: array<Material>;
@group(0) @binding(5) var<storage, read> lamps: array<Lamp>;
// Sum of all samples and their number.
@group(0) @binding(6) var<storage, read_write> light: array<vec4f>;
@group(0) @binding(7) var<storage, read_write> guides: array<Guide>;

@group(1) @binding(0) var tex_sampler: sampler;
@group(1) @binding(1) var color_0: texture_2d_array<f32>;
@group(1) @binding(2) var color_1: texture_2d_array<f32>;
@group(1) @binding(3) var color_2: texture_2d_array<f32>;
@group(1) @binding(4) var surface_0: texture_2d_array<f32>;
@group(1) @binding(5) var surface_1: texture_2d_array<f32>;
@group(1) @binding(6) var surface_2: texture_2d_array<f32>;

const PI = 3.14159265;
const NONE = 0xffffffffu;
const ALPHA_TESTED = 0x80000000u;
const FAR = 1e30;
const STACK = 48u;

var<private> rng: u32;

fn random() -> f32 {
    rng = rng * 747796405u + 2891336453u;
    let x = ((rng >> ((rng >> 28u) + 4u)) ^ rng) * 277803737u;
    return f32((x >> 22u) ^ x) * 2.3283064e-10;
}

fn hash(v: vec3u) -> u32 {
    var h = v * 1664525u + 1013904223u;
    h.x += h.y * h.z; h.y += h.z * h.x; h.z += h.x * h.y;
    h ^= h >> vec3u(16u);
    h.x += h.y * h.z; h.y += h.z * h.x;
    return h.x ^ h.y;
}

fn wrap_axis(t: f32, mode: u32) -> f32 {
    if (mode == 1u) { return clamp(t, 0.0005, 0.9995); }
    if (mode == 2u) { return 1.0 - abs(fract(t * 0.5) * 2.0 - 1.0); }
    return t;
}

fn wrapped(uv: vec2f, mode: u32) -> vec2f {
    return vec2f(wrap_axis(uv.x, mode & 3u), wrap_axis(uv.y, mode >> 2u));
}

// `footprint`: log2 of the covered part of the texture edge.
fn color_map(slot: u32, uv: vec2f, footprint: f32) -> vec4f {
    let layer = slot & 0xffffu;
    switch slot >> 16u {
        case 0u: { return textureSampleLevel(color_0, tex_sampler, uv, layer, footprint + 10.0); }
        case 1u: { return textureSampleLevel(color_1, tex_sampler, uv, layer, footprint + 9.0); }
        default: { return textureSampleLevel(color_2, tex_sampler, uv, layer, footprint + 7.0); }
    }
}

fn surface_map(slot: u32, uv: vec2f, footprint: f32) -> vec4f {
    let layer = slot & 0xffffu;
    switch slot >> 16u {
        case 0u: { return textureSampleLevel(surface_0, tex_sampler, uv, layer, footprint + 10.0); }
        case 1u: { return textureSampleLevel(surface_1, tex_sampler, uv, layer, footprint + 9.0); }
        default: { return textureSampleLevel(surface_2, tex_sampler, uv, layer, footprint + 7.0); }
    }
}

struct Hit { t: f32, index: u32, uv: vec2f }

fn corner_uv(s: Shading, b: vec2f) -> vec2f {
    return s.uv[0] * (1.0 - b.x - b.y) + s.uv[1] * b.x + s.uv[2] * b.y;
}

// Leaves, panes and other surfaces that let some rays through.
fn passes(index: u32, b: vec2f) -> bool {
    let id = shading[index].material;
    if ((id & ALPHA_TESTED) == 0u) { return false; }
    let m = materials[id & ~ALPHA_TESTED];
    var alpha = m.base.w;
    if (m.maps.x != NONE && (m.emission.w > 0.0 || m.maps.z != 0u)) {
        alpha *= color_map(m.maps.x, wrapped(corner_uv(shading[index], b), m.wrap), -9.0).w;
    }
    if (m.emission.w > 0.0) { return alpha < m.emission.w; }
    // The last few percent of a dark pane would cost many samples and show nothing.
    return alpha < 0.95 && random() >= alpha;
}

fn leaf(first: u32, count: u32, ro: vec3f, rd: vec3f, hit: ptr<function, Hit>) {
    for (var i = first; i < first + count; i++) {
        let t = triangles[i];
        let a = vec3f(t.edge_a[0], t.edge_a[1], t.edge_a[2]);
        let b = vec3f(t.edge_b[0], t.edge_b[1], t.edge_b[2]);
        let p = cross(rd, b);
        let det = dot(a, p);
        if (det == 0.0) { continue; }
        let s = ro - vec3f(t.corner[0], t.corner[1], t.corner[2]);
        let u = dot(s, p) / det;
        if (u < 0.0 || u > 1.0) { continue; }
        let q = cross(s, a);
        let v = dot(rd, q) / det;
        let d = dot(b, q) / det;
        if (v < 0.0 || u + v > 1.0 || d <= 0.0 || d >= (*hit).t) { continue; }
        if (passes(i, vec2f(u, v))) { continue; }
        *hit = Hit(d, i, vec2f(u, v));
    }
}

fn slab(low: vec3f, high: vec3f, ro: vec3f, inv: vec3f, limit: f32) -> f32 {
    let a = (low - ro) * inv;
    let b = (high - ro) * inv;
    let n = min(a, b);
    let f = max(a, b);
    let near = max(max(n.x, n.y), max(n.z, 0.0));
    // Slightly wider, so rounding never opens a gap between two boxes.
    let far = min(min(f.x, f.y), min(f.z, limit)) * 1.0000004;
    return select(FAR, near, near <= far);
}

fn trace(ro: vec3f, rd: vec3f, limit: f32, first_hit: bool) -> Hit {
    var hit = Hit(limit, NONE, vec2f(0.0));
    let tiny = abs(rd) < vec3f(1e-9);
    let inv = 1.0 / select(rd, vec3f(1e-9), tiny);
    var stack: array<u32, STACK>;
    var top = 0u;
    var at = 0u;
    loop {
        let n = nodes[at];
        var da = slab(n.low, n.high, ro, inv, hit.t);
        var db = slab(n.low_b, n.high_b, ro, inv, hit.t);
        if (da < FAR && n.count > 0u) { leaf(n.first, n.count, ro, rd, &hit); da = FAR; }
        if (db < FAR && n.count_b > 0u) { leaf(n.first_b, n.count_b, ro, rd, &hit); db = FAR; }
        if (first_hit && hit.index != NONE) { return hit; }
        if (da >= FAR && db >= FAR) {
            if (top == 0u) { break; }
            top--;
            at = stack[top];
            continue;
        }
        if (da < FAR && db < FAR) {
            stack[top] = select(n.first, n.first_b, da <= db);
            top++;
            at = select(n.first_b, n.first, da <= db);
        } else {
            at = select(n.first_b, n.first, da < FAR);
        }
    }
    return hit;
}

fn air() -> CaAir {
    var a = ca_air(frame.eye.y, frame.sun_dir.xyz, frame.sun_color.rgb, frame.sky.rgb, frame.ambient.rgb);
    a.mist = frame.sun_color.w;
    return a;
}

// The sky of the forward renderer. Bounced rays leave out the disc: it is sampled directly.
fn sky(rd: vec3f, disc: bool) -> vec3f {
    let a = air();
    if (disc) { return ca_sky(a, rd, frame.eye.w); }
    let mist = (max(a.eye_y - CA_MIST_BASE_M, 0.0) + CA_MIST_HEIGHT_M) / max(-rd.y, 1e-6);
    return ca_transport(a, rd, min(CA_MIST_RANGE_M, mist), 1.0, true).inscatter;
}

struct Surface {
    p: vec3f,
    ng: vec3f, // both normals face the viewer
    n: vec3f,
    base: vec3f,
    sheet: vec3f,
    thin: f32,
    metallic: f32,
    roughness: f32,
    emission: vec3f,
}

fn surface_at(hit: Hit, rd: vec3f, width: f32) -> Surface {
    let t = triangles[hit.index];
    let s = shading[hit.index];
    let m = materials[s.material & ~ALPHA_TESTED];
    let a = vec3f(t.edge_a[0], t.edge_a[1], t.edge_a[2]);
    let b = vec3f(t.edge_b[0], t.edge_b[1], t.edge_b[2]);
    var o: Surface;
    o.p = vec3f(t.corner[0], t.corner[1], t.corner[2]) + a * hit.uv.x + b * hit.uv.y;
    let normal = cross(a, b);
    let double_area = length(normal);
    o.ng = normal / double_area;
    o.ng *= select(1.0, -1.0, dot(o.ng, rd) > 0.0);
    var n = oct_decode(s.normals[0]) * (1.0 - hit.uv.x - hit.uv.y)
        + oct_decode(s.normals[1]) * hit.uv.x + oct_decode(s.normals[2]) * hit.uv.y;
    n = normalize(n);
    n *= select(1.0, -1.0, dot(n, o.ng) < 0.0);
    let du = s.uv[1] - s.uv[0];
    let dv = s.uv[2] - s.uv[0];
    let det = du.x * dv.y - du.y * dv.x;
    let uv = wrapped(corner_uv(s, hit.uv), m.wrap);
    // Ray cone against the texel density of the triangle.
    let density = sqrt(abs(det) / double_area);
    // Camera rays rely on many samples instead of blur, so textures stay sharp at any angle.
    let footprint = log2(max(width * density, 1e-6)) - 1.0;
    o.base = m.base.rgb;
    if (m.maps.x != NONE) { o.base *= color_map(m.maps.x, uv, footprint).rgb; }
    o.roughness = m.roughness;
    o.metallic = m.metallic;
    if (m.maps.y != NONE) {
        let d = surface_map(m.maps.y, uv, footprint);
        o.roughness *= d.z;
        o.metallic *= d.w;
        let xy = (d.xy * 255.0 - 128.0) / 127.0;
        var tangent = a * dv.y - b * du.y;
        tangent -= n * dot(n, tangent);
        if (abs(det) > 1e-12 && dot(tangent, tangent) > 1e-20) {
            tangent = normalize(tangent * sign(det));
            let bitangent = (b * du.x - a * dv.x) * sign(det);
            let side = cross(n, tangent);
            let second = side * select(1.0, -1.0, dot(side, bitangent) < 0.0);
            let z = sqrt(max(1.0 - dot(xy, xy), 0.0));
            n = normalize((tangent * xy.x + second * xy.y) * m.normal_scale + n * max(z, 0.05));
        }
    }
    // A bumped normal must still be visible.
    let facing = dot(n, rd);
    if (facing > -0.02) { n = normalize(n - rd * (facing + 0.02)); }
    o.n = n;
    o.roughness = clamp(o.roughness, 0.04, 1.0);
    o.metallic = clamp(o.metallic, 0.0, 1.0);
    o.thin = m.sheet.w * (1.0 - o.metallic);
    o.sheet = m.sheet.rgb;
    o.emission = m.emission.rgb;
    return o;
}

// BRDF times cosine: direct_ggx of shader.wgsl plus light through thin sheets.
fn reflectance(s: Surface, v: vec3f, l: vec3f) -> vec3f {
    let nl = dot(s.n, l);
    if (nl * dot(s.ng, l) <= 0.0) { return vec3f(0.0); }
    if (nl < 0.0) { return s.sheet * (s.thin * -nl / PI); }
    let nv = max(dot(s.n, v), 1e-4);
    let h = normalize(v + l);
    let vh = saturate(dot(v, h));
    let a = max(s.roughness * s.roughness, 0.0016);
    let a2 = a * a;
    let c = cross(s.n, h);
    let nh = saturate(dot(s.n, h));
    let q = dot(c, c) + nh * nh * a2;
    let d = a2 / (PI * max(q * q, 1e-12));
    let gl = nv * sqrt(nl * nl * (1.0 - a2) + a2);
    let gv = nl * sqrt(nv * nv * (1.0 - a2) + a2);
    let f0 = mix(vec3f(0.04), s.base, s.metallic);
    let f = f0 + (1.0 - f0) * pow(1.0 - vh, 5.0);
    let diffuse = (1.0 - f) * ((1.0 - s.metallic) * (1.0 - s.thin) / PI) * s.base;
    return nl * (diffuse + d * 0.5 / max(gl + gv, 1e-6) * f);
}

fn basis(n: vec3f) -> mat3x3f {
    let s = select(-1.0, 1.0, n.z >= 0.0);
    let a = -1.0 / (s + n.z);
    let b = n.x * n.y * a;
    return mat3x3f(vec3f(1.0 + s * n.x * n.x * a, s * b, -s * n.x), vec3f(b, s + n.y * n.y * a, -n.y), n);
}

fn specular_share(s: Surface, v: vec3f) -> f32 {
    let f0 = mix(vec3f(0.04), s.base, s.metallic);
    let f = f0 + (1.0 - f0) * pow(1.0 - saturate(dot(s.n, v)), 5.0);
    let luma = vec3f(0.2126, 0.7152, 0.0722);
    let spec = dot(f, luma);
    let diff = dot(mix(s.base, s.sheet, s.thin), luma) * (1.0 - s.metallic);
    return select(clamp(spec / max(spec + diff, 1e-4), 0.1, 0.9), 1.0, diff < 1e-4);
}

// Probability density of `bounce` for the direction l.
fn density(s: Surface, v: vec3f, l: vec3f, share: f32) -> f32 {
    let nl = dot(s.n, l);
    if (nl <= 0.0) { return (1.0 - share) * s.thin * -nl / PI; }
    let h = normalize(v + l);
    let nv = max(dot(s.n, v), 1e-4);
    let a = max(s.roughness * s.roughness, 0.0016);
    let a2 = a * a;
    let c = cross(s.n, h);
    let nh = saturate(dot(s.n, h));
    let q = dot(c, c) + nh * nh * a2;
    let d = a2 / (PI * max(q * q, 1e-12));
    let g1 = 2.0 * nv / (nv + sqrt(a2 + (1.0 - a2) * nv * nv));
    return share * g1 * d / (4.0 * nv) + (1.0 - share) * (1.0 - s.thin) * nl / PI;
}

fn bounce(s: Surface, v: vec3f, share: f32) -> vec3f {
    let frame_n = basis(s.n);
    let r = sqrt(random());
    let phi = 2.0 * PI * random();
    let disk = r * vec2f(cos(phi), sin(phi));
    if (random() >= share) {
        let side = select(1.0, -1.0, random() < s.thin);
        return frame_n * vec3f(disk, side * sqrt(max(1.0 - r * r, 0.0)));
    }
    // Visible normals of GGX, Heitz 2018.
    let a = max(s.roughness * s.roughness, 0.0016);
    let local = v * frame_n;
    let vh = normalize(vec3f(a * local.xy, max(local.z, 1e-4)));
    let len = dot(vh.xy, vh.xy);
    let t1 = select(vec3f(1.0, 0.0, 0.0), vec3f(-vh.y, vh.x, 0.0) * inverseSqrt(max(len, 1e-20)), len > 1e-12);
    let t2 = cross(vh, t1);
    let w = 0.5 * (1.0 + vh.z);
    let y = mix(sqrt(max(1.0 - disk.x * disk.x, 0.0)), disk.y, w);
    let nh = disk.x * t1 + y * t2 + sqrt(max(1.0 - disk.x * disk.x - y * y, 0.0)) * vh;
    let h = frame_n * normalize(vec3f(a * nh.xy, max(nh.z, 0.0)));
    return reflect(-v, h);
}

// Moves a ray origin off its surface by a few float steps (Wächter and Binder).
fn lift(p: vec3f, n: vec3f) -> vec3f {
    let ulps = vec3i(256.0 * n);
    let moved = bitcast<vec3f>(bitcast<vec3i>(p) + select(ulps, -ulps, p < vec3f(0.0)));
    return select(moved, p + n * (1.0 / 65536.0), abs(p) < vec3f(1.0 / 32.0)) + n * 1e-4;
}

fn direct_light(s: Surface, v: vec3f) -> vec3f {
    var sum = vec3f(0.0);
    let r = sqrt(random());
    let phi = 2.0 * PI * random();
    let disk = r * vec2f(cos(phi), sin(phi));
    if (any(frame.sun_color.rgb > vec3f(0.0))) {
        let l = normalize(basis(-frame.sun_dir.xyz) * vec3f(disk * frame.sun_dir.w, 1.0));
        let f = reflectance(s, v, l);
        if (any(f > vec3f(0.0))) {
            let origin = lift(s.p, s.ng * sign(dot(s.ng, l)));
            if (trace(origin, l, FAR, true).index == NONE) { sum += f * frame.sun_color.rgb; }
        }
    }
    let count = frame.run.z;
    if (count == 0u) { return sum; }
    // Pick one lamp in proportion to the light it sends here.
    var total = 0.0;
    var chosen = vec3f(0.0);
    var power = vec3f(0.0);
    for (var i = 0u; i < count; i++) {
        let lamp = lamps[i];
        let d = lamp.position.xyz - s.p;
        let sq = dot(d, d);
        let range = lamp.position.w;
        if (sq >= range * range) { continue; }
        let x = sq / (range * range);
        let window = (1.0 - x * x) * (1.0 - x * x);
        var e = lamp.power.rgb * (window / max(sq, 0.01));
        if (lamp.power.w > 0.5) {
            e *= smoothstep(cos(radians(35.0)), cos(radians(25.0)), dot(-d, lamp.axis.xyz) * inverseSqrt(max(sq, 1e-12)));
        }
        let weight = dot(e, vec3f(0.2126, 0.7152, 0.0722));
        if (weight <= 0.0) { continue; }
        total += weight;
        if (random() * total < weight) {
            power = e / weight;
            chosen = lamp.position.xyz;
        }
    }
    if (total <= 0.0) { return sum; }
    // A bulb of 4 cm softens its shadows.
    let bulb = chosen + 0.04 * (basis(normalize(chosen - s.p)) * vec3f(disk, 0.0));
    let d = bulb - s.p;
    let dist = length(d);
    let l = d / max(dist, 1e-6);
    let f = reflectance(s, v, l);
    if (all(f <= vec3f(0.0))) { return sum; }
    let origin = lift(s.p, s.ng * sign(dot(s.ng, l)));
    // The model of the lamp itself must not block its light.
    if (trace(origin, l, max(dist - 0.25, 0.01), true).index != NONE) { return sum; }
    return sum + f * power * total;
}

fn radiance(pixel: vec2f, guide: ptr<function, Guide>) -> vec3f {
    let ray = camera_ray(frame, pixel);
    var ro = ray[0];
    var rd = ray[1];
    var sum = vec3f(0.0);
    var weight = vec3f(1.0);
    var width = 0.0;
    var spread = frame.eye.w;
    var floor_roughness = 0.0;
    *guide = Guide(oct_encode(-rd), pack2x16unorm(vec2f(1.0)), pack2x16unorm(vec2f(1.0)), -1.0);
    for (var depth = 0u; ; depth++) {
        let hit = trace(ro, rd, FAR, false);
        var add: vec3f;
        if (hit.index == NONE) {
            add = weight * sky(rd, depth == 0u);
        } else {
            width += spread * hit.t;
            var s = surface_at(hit, rd, width);
            let v = -rd;
            if (depth == 0u) {
                let f0 = mix(vec3f(0.04), s.base, s.metallic);
                let albedo = max(mix(s.base, f0, s.metallic), vec3f(0.02));
                *guide = Guide(oct_encode(s.n), pack2x16unorm(albedo.rg), pack2x16unorm(vec2f(albedo.b, 0.0)), hit.t);
                // Mist between the camera and the scene, as in the forward renderer.
                let path = ca_transport(air(), rd, hit.t, 1.0, false);
                sum += path.inscatter;
                weight *= path.transmittance;
            }
            // Light focused by polished surfaces onto rough ones would only add sparks.
            s.roughness = max(s.roughness, floor_roughness);
            add = weight * (s.emission + direct_light(s, v));
            if (depth < frame.run.y) {
                let share = specular_share(s, v);
                let l = bounce(s, v, share);
                let f = reflectance(s, v, l);
                let pdf = density(s, v, l, share);
                if (pdf > 1e-7 && any(f > vec3f(0.0))) {
                    weight *= f / pdf;
                    ro = lift(s.p, s.ng * sign(dot(s.ng, l)));
                    rd = l;
                    spread = max(spread, 0.25 * s.roughness);
                    floor_roughness = max(floor_roughness, 0.6 * s.roughness);
                } else {
                    weight = vec3f(0.0);
                }
            } else {
                weight = vec3f(0.0);
            }
        }
        if (depth > 0u) {
            // Rare bright paths: trade a little energy for a clean image.
            let peak = max(add.x, max(add.y, add.z));
            add *= min(1.0, 12.0 / max(peak, 1e-6));
        }
        sum += add;
        if (hit.index == NONE) { break; }
        var keep = max(weight.x, max(weight.y, weight.z));
        if (depth >= 1u) {
            keep = min(keep, 0.95);
            if (random() >= keep) { break; }
            weight /= keep;
        }
        if (keep <= 0.0) { break; }
    }
    return sum;
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    let size = frame.size.xy;
    let pixel = id.xy + vec2u(0u, frame.size.z);
    if (pixel.x >= size.x || pixel.y >= frame.size.w) { return; }
    let index = pixel.y * size.x + pixel.x;
    rng = hash(vec3u(pixel, frame.run.x));
    let offset = vec2f(random(), random());
    var guide: Guide;
    var c = radiance(vec2f(pixel) + offset, &guide);
    if (!all(c >= vec3f(0.0)) || !all(c < vec3f(65000.0))) { c = vec3f(0.0); }
    let before = light[index];
    if (before.w >= 1.0) {
        let n = before.w;
        let old = guides[index];
        let albedo = mix(guide_albedo(old), guide_albedo(guide), 1.0 / (n + 1.0));
        guide.albedo_rg = pack2x16unorm(albedo.rg);
        guide.albedo_b = pack2x16unorm(vec2f(albedo.b, 0.0));
        guide.normal = old.normal;
        guide.distance = old.distance;
        light[index] = before + vec4f(c, 1.0);
    } else {
        light[index] = vec4f(c, 1.0);
    }
    guides[index] = guide;
}
