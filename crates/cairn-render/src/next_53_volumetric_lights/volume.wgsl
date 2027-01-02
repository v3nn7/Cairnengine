// Composed after experimental_atmosphere/atmosphere.wgsl.
// +Y up, metres, linear scene radiance. No ambient, sun or surface term here.
struct VlLamp {
    position_range: vec4f,
    power_inner: vec4f,
    axis_outer: vec4f,
    steps: vec4u,
}

struct VlView {
    inverse: mat4x4f,
    eye_end: vec4f,
    lamps: array<VlLamp, 4>,
}

@group(0) @binding(0) var<uniform> vl: VlView;
@group(0) @binding(1) var vl_depth: texture_depth_2d;

struct VlVertex {
    @builtin(position) position: vec4f,
    @location(0) @interpolate(flat) slot: u32,
}

@vertex fn vs_volume(@builtin(vertex_index) i: u32, @builtin(instance_index) slot: u32) -> VlVertex {
    let uv = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    return VlVertex(vec4f(uv * 2.0 - 1.0, 0.0, 1.0), slot);
}

// ca_transport's local-path optical depth only. Compute the dry midpoint
// column and analytic height integral on both the light and the view legs.
fn vl_tau(y0: f32, y1: f32, d: f32) -> vec3f {
    let columns = d * exp(-max(0.5 * (y0 + y1), 0.0) / CA_HEIGHTS);
    let span = min(d, max(CA_MIST_RANGE_M, 0.0));
    let end_y = mix(y0, y1, span / max(d, 1e-8));
    let mist = max(CA_MIST_EXTINCTION, 0.0) * span * ca_mean_mist(y0, end_y);
    return CA_RAYLEIGH * columns.x + CA_AEROSOL * columns.y + mist;
}

// Differential scattering coefficient times normalized phase, in 1/(m sr).
// The forward model uses unit Rayleigh, 0.90 aerosol and 0.97 mist albedo.
fn vl_scatter(y: f32, t: f32, mu: f32) -> vec3f {
    let dry = exp(-max(y, 0.0) / CA_HEIGHTS);
    let rayleigh = CA_RAYLEIGH * dry.x * 0.0596831 * (1.0 + mu * mu);
    let aerosol = CA_AEROSOL * dry.y * 0.90 * ca_hg(mu, 0.76);
    let mist = select(0.0, max(CA_MIST_EXTINCTION, 0.0) * ca_mean_mist(y, y), t < CA_MIST_RANGE_M);
    return rayleigh + aerosol + mist * 0.97 * ca_hg(mu, 0.62);
}

// Signed distance u from the closest point to the lamp. Intersect the
// range sphere, the eye-to-depth interval and the positive half-cone.
// In the ray plane the cone inequality becomes q*cos(theta-centre) >= outer.
// This avoids unstable quadratic roots along the edge of the cone.
fn vl_interval(lamp: VlLamp, ray: vec3f, foot: vec3f, b: f32, centre: f32, end: f32) -> vec2f {
    let r = lamp.position_range.w;
    let half_span = sqrt(max(0.0, (r - b) * (r + b)));
    var lo = max(-half_span, -centre);
    var hi = min(half_span, end - centre);
    let outer = lamp.axis_outer.w;
    if (hi <= lo || outer < 0.0) { return vec2f(lo, hi); }
    let axis = lamp.axis_outer.xyz;
    let z = dot(axis, ray);
    if (b < 1e-6) {
        if (z >= outer) { return vec2f(max(lo, 0.0), hi); }
        if (-z >= outer) { return vec2f(lo, min(hi, 0.0)); }
        return vec2f(0.0);
    }
    let x = dot(axis, foot) / b;
    let q = length(vec2f(x, z));
    if (q <= outer) { return vec2f(0.0); }
    let angle = atan2(z, x);
    let extent = acos(clamp(outer / q, 0.0, 1.0));
    let a0 = atan2(lo, b);
    let a1 = atan2(hi, b);
    if (a1 <= angle - extent || a0 >= angle + extent) { return vec2f(0.0); }
    if (a0 < angle - extent) { lo = max(lo, b * tan(angle - extent)); }
    if (a1 > angle + extent) { hi = min(hi, b * tan(angle + extent)); }
    return vec2f(lo, hi);
}

// Half width of a lamp head. Its beam leaves a whole glass plate, so the beam starts as wide
// as the plate instead of at a point in front of it.
const VL_HEAD_M: f32 = 0.28;

fn vl_integrate(source: VlLamp, ray: vec3f, end: f32) -> vec3f {
    let eye = vl.eye_end.xyz;
    var lamp = source;
    let spot = source.axis_outer.w > 0.0;
    if (spot) {
        let c = source.axis_outer.w;
        let back = VL_HEAD_M * c / sqrt(max(1.0 - c * c, 0.01));
        lamp.position_range = vec4f(source.position_range.xyz - source.axis_outer.xyz * back, source.position_range.w + back);
    }
    let to_light = lamp.position_range.xyz - eye;
    let centre = dot(ray, to_light);
    let foot = ray * centre - to_light;
    let b = length(foot);
    let range = lamp.position_range.w;
    if (b >= range || centre + range <= 0.0 || centre - range >= end) { return vec3f(0.0); }
    let hit = vl_interval(lamp, ray, foot, b, centre, end);
    let steps = min(lamp.steps.x, 32u);
    if (hit.y <= hit.x || steps == 0u) { return vec3f(0.0); }

    // Equiangular midpoint quadrature. u = k*tan(theta), du/dtheta =
    // (k*k + u*u)/k. k >= 10 cm matches Cairn's near-emitter regularizer.
    // For a short distant segment use linear steps to avoid angle cancellation.
    let k = max(b, 0.1);
    let a0 = atan2(hit.x, k);
    let da = atan2(hit.y, k) - a0;
    let inv_count = 1.0 / f32(steps);
    var total = vec3f(0.0);
    for (var i = 0u; i < steps; i++) {
        let f = (f32(i) + 0.5) * inv_count;
        var u = mix(hit.x, hit.y, f);
        var ds = (hit.y - hit.x) * inv_count;
        if (da > 0.001) {
            u = clamp(k * tan(a0 + f * da), hit.x, hit.y);
            ds = da * inv_count * (k * k + u * u) / k;
        }
        let t = clamp(centre + u, 0.0, end);
        let from_light = foot + u * ray;
        let d2 = dot(from_light, from_light);
        let d = sqrt(max(1e-12, d2));
        let dir = from_light / d;
        var cone = 1.0;
        if (lamp.axis_outer.w >= 0.0) {
            // Air blurs the edge of a beam, which a surface does not.
            let c = dot(dir, lamp.axis_outer.xyz);
            cone = smoothstep(lamp.axis_outer.w, 1.0, c);
        }
        // Same finite-range inverse square as shader.wgsl::punctual_attenuation.
        // The distance counts from the plate, and the plate is as near as its own size.
        let from_plate = eye + t * ray - source.position_range.xyz;
        let fall_sq = select(d2, dot(from_plate, from_plate) + VL_HEAD_M * VL_HEAD_M, spot);
        let reach = source.position_range.w;
        let relative_sq = fall_sq / max(reach * reach, 1e-4);
        let window = saturate(1.0 - relative_sq * relative_sq);
        let along = dot(from_plate, source.axis_outer.xyz);
        let lit = select(1.0, smoothstep(-0.02, 0.05, along), spot);
        let weight = lit * cone * window * window * ds / max(fall_sq, 0.01);
        let y = eye.y + t * ray.y;
        let tau = vl_tau(eye.y, y, t) + vl_tau(lamp.position_range.y, y, d);
        let mu = clamp(dot(dir, -ray), -1.0, 1.0);
        total += exp(-tau) * vl_scatter(y, t, mu) * weight;
    }
    // Leave FP16 headroom for all four emitters in the additive target.
    return min(total * lamp.power_inner.rgb, vec3f(15000.0));
}

@fragment fn fs_volume(in: VlVertex) -> @location(0) vec4f {
    let z = textureLoad(vl_depth, vec2i(in.position.xy), 0);
    let uv = in.position.xy / vec2f(textureDimensions(vl_depth));
    let clip = vec4f(uv * vec2f(2.0, -2.0) + vec2f(-1.0, 1.0), z, 1.0);
    let world = vl.inverse * clip;
    // z=1 also works with an infinite far plane (homogeneous direction).
    let delta = world.xyz - vl.eye_end.xyz * world.w;
    let len = length(delta);
    if (len < 1e-8 || world.w < 0.0) { return vec4f(0.0); }
    let end = min(vl.eye_end.w, len / max(world.w, 1e-8));
    return vec4f(vl_integrate(vl.lamps[in.slot], delta / len, end), 0.0);
}
