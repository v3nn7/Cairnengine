// CameraUniform prefix from cairn-render. World space is in metres, +Y up.
struct CloudCamera {
    view_proj: mat4x4f,
    inv_view_proj: mat4x4f,
    light_view_proj: mat4x4f,
    camera_pos: vec4f,
    sun_dir: vec4f,
    sun_color: vec4f,
    ambient_color: vec4f,
    sky_color: vec4f,
}

struct CloudFrame {
    layer: vec4f,
    shape: vec4f,
    weather: vec4f,
    march: vec4f,
    profile: array<vec4f, 26>,
}

@group(0) @binding(0) var<uniform> camera: CloudCamera;
@group(0) @binding(1) var<uniform> cloud: CloudFrame;
@group(0) @binding(2) var noise: texture_3d<f32>;
@group(0) @binding(3) var filter_noise: sampler;
@group(1) @binding(0) var scene_depth: texture_depth_2d;

struct CloudVertex {
    @builtin(position) position: vec4f,
    @location(0) ndc: vec2f,
}

@vertex
fn vs_clouds(@builtin(vertex_index) id: u32) -> CloudVertex {
    let ndc = vec2f(f32((id << 1u) & 2u), f32(id & 2u)) * 2.0 - 1.0;
    return CloudVertex(vec4f(ndc, 0.0, 1.0), ndc);
}

// Rationalized height and quadratic roots avoid subtracting two Earth radii
// to find a metre-scale altitude or entry distance near the camera.
fn altitude(p: vec3f) -> f32 {
    let r = cloud.layer.z;
    if (r == 0.0) { return p.y; }
    let d = dot(p, p) + 2.0 * r * p.y;
    return d / (sqrt(max(0.0, d + r * r)) + r);
}

fn ball(origin: vec3f, ray: vec3f, height: f32) -> vec2f {
    let r = cloud.layer.z;
    let b = dot(origin, ray) + r * ray.y;
    let c = dot(origin, origin) - height * height + 2.0 * r * (origin.y - height);
    let disc = b * b - c;
    if (disc <= 0.0) { return vec2f(1.0, -1.0); }
    let q = -b - select(-sqrt(disc), sqrt(disc), b >= 0.0);
    let other = c / q;
    return vec2f(min(q, other), max(q, other));
}

// Two intervals allow a grazing ray to leave the shell through its inner
// boundary and re-enter it. Neither empty space nor solid ground is marched.
fn intervals(origin: vec3f, ray: vec3f, limit: f32) -> vec4f {
    if (cloud.layer.z == 0.0) {
        if (abs(ray.y) < 1e-6) {
            if (origin.y < cloud.march.x || origin.y > cloud.march.y) {
                return vec4f(0.0);
            }
            return vec4f(0.0, limit, limit, limit);
        }
        let t = (cloud.march.xy - origin.y) / ray.y;
        let lo = clamp(min(t.x, t.y), 0.0, limit);
        let hi = clamp(max(t.x, t.y), 0.0, limit);
        return vec4f(lo, hi, hi, hi);
    }

    let outer = ball(origin, ray, cloud.march.y);
    let lo = max(outer.x, 0.0);
    var hi = min(outer.y, limit);
    let ground = ball(origin, ray, 0.0);
    if (ground.x >= 0.0 && ground.x < ground.y) { hi = min(hi, ground.x); }
    if (lo >= hi) { return vec4f(0.0); }
    let inner = ball(origin, ray, cloud.march.x);
    if (inner.x >= inner.y) { return vec4f(lo, hi, hi, hi); }
    return vec4f(lo, clamp(inner, vec2f(lo), vec2f(hi)), hi);
}

fn vertical_profile(h: f32) -> f32 {
    let u = saturate(h) * 100.0;
    let i = u32(u);
    let j = i + 1u;
    return mix(cloud.profile[i / 4u][i % 4u], cloud.profile[j / 4u][j % 4u], fract(u));
}

// The coarser, rotated weather field breaks up repeated silhouettes.
fn density(p: vec3f, height: f32, detail: f32) -> f32 {
    let h = (height - cloud.layer.x) * cloud.layer.y;
    let profile = vertical_profile(h);
    if (profile <= 0.0 || (cloud.shape.x == 1.0 && cloud.shape.y == 0.0)) { return profile; }
    let xz = p.xz * cloud.weather.z - cloud.weather.xy;
    let region = vec3f(0.4 * xz.x + 0.3 * xz.y, 0.31, 0.4 * xz.y - 0.3 * xz.x);
    let weather = textureSampleLevel(noise, filter_noise, region, 0.0).r;
    let uvw = vec3f(xz.x, (height - cloud.layer.x) * cloud.weather.z, xz.y)
              + vec3f(0.57, 0.23, 0.69);
    let n = textureSampleLevel(noise, filter_noise, uvw, 0.0);
    let field = dot(n, vec4f(0.43, 0.16, 0.08, 0.03)) + 0.30 * weather;
    let cover = cloud.shape.x;
    let edge = field - (1.0 - cover) - 0.09 * (1.0 - profile);
    if (edge <= 0.0 && cover < 0.90) { return 0.0; }

    // Filter sub-cell turbulence when a step is longer than its wavelength.
    // Light rays use the expected erosion instead of resolving small lobes.
    var erosion = 0.13;
    if (detail > 0.0 && cloud.shape.y > 0.0) {
        let lobes = textureSampleLevel(noise, filter_noise, uvw.zxy * 5.0 + 0.12 * n.gba, 0.0);
        let medium = dot(lobes, vec4f(0.17, 0.55, 0.20, 0.08));
        var fine = 0.5;
        if (detail > 0.45) {
            let curls = textureSampleLevel(noise, filter_noise, uvw.yzx * 19.0 + 0.16 * lobes.gba, 0.0);
            fine = mix(0.5, dot(curls, vec4f(0.36, 0.40, 0.16, 0.08)), smoothstep(0.45, 1.0, detail));
        }
        erosion = mix(erosion, max(0.0, 0.66 - 0.76 * medium - 0.36 * fine), detail);
    }
    let body = smoothstep(0.0, 0.14, edge - cloud.shape.y * erosion);
    let cut = clamp(cloud.shape.y * erosion, 0.0, 0.99);
    let overcast = saturate((profile - cut) / (1.0 - cut));
    return mix(profile * body, overcast, smoothstep(0.90, 1.0, cover));
}

// Quadratic spacing resolves nearby self-shadowing. Bound the oblique light
// path to three layer depths and stop when the direct beam is extinguished.
fn sun_depth(p: vec3f, height: f32, sun: vec3f) -> f32 {
    let cap = 3.0 * (cloud.march.y - cloud.march.x);
    var distance = min(cap, (cloud.march.y - height) / max(1e-5, sun.y));
    if (cloud.layer.z > 0.0) {
        distance = min(cap, ball(p, sun, cloud.march.y).y);
    }
    if (distance <= 0.0) { return 0.0; }
    let steps = u32(cloud.march.w);
    var prev = 0.0;
    var tau = 0.0;
    for (var j = 1u; j <= steps; j++) {
        let u = f32(j) / cloud.march.w;
        let next = distance * u * u;
        let q = p + sun * (0.5 * (prev + next));
        tau += density(q, altitude(q), 0.0) * cloud.layer.w * (next - prev);
        if (tau > 10.0) { break; }
        prev = next;
    }
    return tau;
}

// Normalized Henyey-Greenstein phase function for cloud droplets.
fn hg(mu: f32, g: f32) -> f32 {
    let d = max(1.0 + g * g - 2.0 * g * mu, 1e-5);
    return (1.0 - g * g) * 0.07957747 * inverseSqrt(d) / d;
}

@fragment
fn fs_clouds(input: CloudVertex) -> @location(0) vec4f {
    let a = camera.inv_view_proj * vec4f(input.ndc, 0.0, 1.0);
    let b = camera.inv_view_proj * vec4f(input.ndc, 1.0, 1.0);
    let origin = a.xyz / a.w;
    let ray = normalize(b.xyz * a.w - a.xyz * b.w);
    var limit = cloud.weather.w;
    let depth = textureLoad(scene_depth, vec2i(input.position.xy), 0);
    // Forward Z. Clear depth is open sky, even with a short camera far plane.
    if (depth < 1.0) {
        let surface = camera.inv_view_proj * vec4f(input.ndc, depth, 1.0);
        limit = clamp(dot(surface.xyz / surface.w - origin, ray), 0.0, limit);
    }
    let span = intervals(origin, ray, limit);
    let first = span.y - span.x;
    let length_m = first + (span.w - span.z);
    if (length_m <= 0.0) { return vec4f(0.0); }

    let l = -camera.sun_dir.xyz;
    let sun = l * inverseSqrt(max(dot(l, l), 1e-10));
    let solar = max(camera.sun_color.rgb, vec3f(0.0)) * smoothstep(0.0, 0.08, sun.y);
    let mu = clamp(dot(ray, sun), -1.0, 1.0);
    let phase = 0.75 * hg(mu, cloud.shape.z) + 0.15 * hg(mu, -0.21) + 0.10 * hg(mu, 0.78);
    let ambient = max(camera.ambient_color.rgb, vec3f(0.0));
    let sky = max(camera.sky_color.rgb, vec3f(0.0));

    // Screen-stable jitter avoids moving grain when a replay is paused.
    let pixel = vec2u(input.position.xy);
    var seed = pixel.x * 73856093u ^ pixel.y * 19349663u;
    seed = (seed ^ (seed >> 16u)) * 0x7feb352du;
    seed = (seed ^ (seed >> 15u)) * 0x846ca68bu;
    let ds = length_m / cloud.march.z;
    let spacing = ds * cloud.weather.z;
    let detail = 1.0 - smoothstep(0.006, 0.045, spacing);
    // Sparse grazing rays need a wider offset to hide individual sample planes.
    let amount = mix(0.28, 1.0, smoothstep(0.006, 0.026, spacing));
    let jitter = 0.5 + amount * (f32(seed >> 16u) / 65536.0 - 0.5);
    var transmittance = 1.0;
    var result = vec4f(0.0);
    for (var i = 0u; i < u32(cloud.march.z); i++) {
        let s = ds * (f32(i) + jitter);
        let t = select(span.x + s, span.z + (s - first), s >= first);
        let p = origin + t * ray;
        let height = altitude(p);
        let d = density(p, height, detail);
        if (d <= 0.0) { continue; }

        let h = saturate((height - cloud.march.x) / (cloud.march.y - cloud.march.x));
        var light = ambient * (0.42 + 0.74 * h) + sky * (0.18 + h);
        if (any(solar > vec3f(0.0))) {
            let tau = sun_depth(p, height, sun);
            let powder = 1.0 - 0.55 * cloud.shape.w * exp(-2.0 * (tau + d));
            let beam = 7.0 * phase * exp(-tau) * powder;
            // Two broader, less attenuated orders approximate multiple scattering.
            let diffuse = 0.28 * exp(-0.35 * tau) + 0.06 * exp(-0.08 * tau);
            light += solar * (beam + diffuse);
        }

        // Analytic Beer-Lambert integral over one homogeneous segment.
        let step_t = exp(-cloud.layer.w * d * ds);
        let fade = 1.0 - smoothstep(0.060, 1.0, t / cloud.weather.w);
        let weight = transmittance * (1.0 - step_t) * fade;
        result += weight * vec4f(light, 1.0);
        transmittance *= step_t;
        if (transmittance < 0.003) { break; }
    }
    // Premultiplied RGB + opacity. The destination already contains the sky.
    return result;
}
