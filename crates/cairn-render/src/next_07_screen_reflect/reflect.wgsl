// CameraUniform prefix. Forward depth in [0, 1], cleared to 1, top-left UV origin.
struct Camera {
    vp: mat4x4<f32>,
    inv_vp: mat4x4<f32>,
    light_vp: mat4x4<f32>,
    eye: vec4<f32>,
}
struct Params {
    march: vec4<f32>,   // maximum distance, stride, stride growth, ray bias
    fade: vec4<f32>,    // thickness, edge margin, roughness fade start and end
    angles: vec4<f32>,  // grazing, camera-facing start and end, intensity
    steps: u32,
    bisections: u32,
    jitter: f32,
    padding: u32,
}

@group(0) @binding(0) var<uniform> camera: Camera;
@group(0) @binding(1) var<uniform> cfg: Params;
@group(0) @binding(2) var depths: texture_depth_2d;
@group(0) @binding(3) var opaque: texture_2d<f32>;
@group(0) @binding(4) var surfaces: texture_2d<f32>;
@group(0) @binding(5) var fallback: texture_2d<f32>;
@group(0) @binding(6) var response: texture_2d<f32>;

@vertex
fn fullscreen(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(f32((i << 1u) & 2u) * 2.0 - 1.0, f32(i & 2u) * 2.0 - 1.0, 0.0, 1.0);
}

struct Ray {
    start: vec4<f32>,
    step_clip: vec4<f32>,
    size: vec2<f32>,
    origin_pixel: vec2<i32>,
    z_scale: f32,
    w_scale: f32,
}

struct Probe {
    uv: vec2<f32>,
    pixel: vec2<i32>,
    delta: f32,
    outside: bool,
}

fn probe(ray: Ray, t: f32) -> Probe {
    let clip = ray.start + t * ray.step_clip;
    if (clip.w <= 0.0 || clip.z < 0.0 || clip.z >= clip.w || any(abs(clip.xy) >= vec2<f32>(clip.w))) {
        return Probe(vec2<f32>(0.0), vec2<i32>(0), -1.0, true);
    }
    let uv = clip.xy / clip.w * vec2<f32>(0.5, -0.5) + 0.5;
    let ij = vec2<i32>(uv * ray.size);
    if (any(ij >= vec2<i32>(ray.size))) {
        return Probe(uv, ij, -1.0, true);
    }
    // Empty space and the receiver texel cannot be hits, even during refinement.
    if (all(ij == ray.origin_pixel)) { return Probe(uv, ij, -1.0, false); }
    let z = textureLoad(depths, ij, 0);
    if (z >= 1.0) { return Probe(uv, ij, -1.0, false); }

    // For positive view depth D, clip.z = A*D+B and clip.w = C*D+E.
    // Subtract z_scene*clip.w from clip.z to get (A-C*z_scene)*(D_ray-D_scene).
    // This compares axial world units for both Cairn projections, never raw NDC.
    let scale = ray.z_scale - z * ray.w_scale;
    if (scale <= 0.0) { return Probe(uv, ij, -1.0, true); }
    return Probe(uv, ij, (clip.z - z * clip.w) / scale, false);
}

// Match ssr.rs even when a user has selected equal fade thresholds.
fn falling(start: f32, end: f32, x: f32) -> f32 {
    if (x <= start) { return 1.0; }
    if (x >= end) { return 0.0; }
    return 1.0 - smoothstep(start, end, x);
}

fn edge_fade(uv: vec2<f32>) -> f32 {
    let margin = vec2<f32>(cfg.fade.y);
    let f = smoothstep(vec2<f32>(0.0), margin, uv)
          * smoothstep(vec2<f32>(0.0), margin, 1.0 - uv);
    return f.x * f.y;
}

// A spatial reflection footprint, not a blur of the final image. Only the
// traced radiance is filtered; material edges, direct light and silhouettes
// remain in the original HDR image. Invalid taps return support to the environment.
fn gloss_filter(hit: Probe, rough: f32, ray_t: f32, ray: Ray, hit_n: vec3f) -> vec4f {
    let hit_z = textureLoad(depths, hit.pixel, 0);
    let uv0 = (vec2f(hit.pixel) + 0.5) / ray.size;
    let q0 = camera.inv_vp * vec4f(uv0 * vec2f(2.0,-2.0) + vec2f(-1.0,1.0), hit_z, 1.0);
    let center = textureLoad(opaque, hit.pixel, 0).rgb;
    if (q0.w <= 1e-6) { return vec4f(center,0.0); }
    let world_hit = q0.xyz / q0.w;
    let scale_y = length(vec3f(camera.vp[0].y,camera.vp[1].y,camera.vp[2].y));
    // Polished mirrors should retain resolved details, regardless of path length.
    // GGX uses alpha=r^2; only the resolvable lobe, not edge confidence, controls blur.
    let alpha = rough * rough;
    let cone_m = ray_t * alpha * mix(0.12,0.42,smoothstep(0.14,0.48,rough));
    if (rough<=0.10) { return vec4f(center,1.0); }
    let px_m = 0.5 * ray.size.y * scale_y / max((ray.start + ray_t * ray.step_clip).w,0.02);
    let projected = cone_m * px_m;
    // Keep sharp mirrors sharp. A quartic transition avoids a visible pop
    // when the next wider lobe becomes resolvable.
    if (projected < 0.25) { return vec4f(center,1.0); }
    let radius = clamp(projected, 0.5, 10.0);
    let ring = array<vec2f,12>(
        vec2f(0.39,0.0),vec2f(0.0,0.39),vec2f(-0.39,0.0),vec2f(0.0,-0.39),
        vec2f(0.83,0.344),vec2f(0.344,0.83),vec2f(-0.344,0.83),vec2f(-0.83,0.344),
        vec2f(-0.83,-0.344),vec2f(-0.344,-0.83),vec2f(0.344,-0.83),vec2f(0.83,-0.344));
    var sum = center * 1.4;
    var accepted = 1.4;
    let tol = max(0.035, cone_m * 0.28);
    let size = vec2i(ray.size);
    for (var k=0u;k<12u;k++) {
        let w = select(0.55,0.95,k < 4u);
        let sample_pos = vec2i(floor(hit.uv * ray.size + radius * ring[k]));
        if (any(sample_pos < vec2i(0)) || any(sample_pos >= size)) { continue; }
        let z = textureLoad(depths,sample_pos,0);
        if (z >= 1.0) { continue; }
        let uv = (vec2f(sample_pos)+0.5)/ray.size;
        let h = camera.inv_vp * vec4f(uv*vec2f(2.0,-2.0)+vec2f(-1.0,1.0),z,1.0);
        if (h.w <= 1e-6) { continue; }
        let delta = h.xyz/h.w-world_hit;
        let normal = textureLoad(surfaces,sample_pos,0).xyz;
        // A neighbouring object or the far side of the silhouette cannot leak
        // through a bevel. Coplanar high-frequency texture can blur freely.
        let support = (1.0-smoothstep(tol,2.0*tol,abs(dot(delta,hit_n))))
            * smoothstep(0.30,0.78,dot(normal,hit_n));
        sum += w * support * textureLoad(opaque,sample_pos,0).rgb;
        accepted += w * support;
    }
    let blend = smoothstep(0.25,1.2,projected);
    let support = smoothstep(0.10,0.84,accepted/9.6);
    // Without a color pyramid, incomplete/too-wide lobes fade back into the
    // rough environment rather than creating ghost mirrors or leaking borders.
    let supported_width = 1.0 - 0.85 * smoothstep(10.0,37.0,projected);
    return vec4f(mix(center,sum/max(accepted,1e-5),blend),
        mix(1.0,support*supported_width,blend));
}

@fragment
fn resolve(@builtin(position) pixel: vec4<f32>) -> @location(0) vec4<f32> {
    let ij = vec2<i32>(pixel.xy);
    let base = textureLoad(opaque, ij, 0);
    let depth = textureLoad(depths, ij, 0);
    if (depth >= 1.0) { return base; }
    let surface = textureLoad(surfaces, ij, 0);
    if (surface.w >= cfg.fade.w || dot(surface.xyz, surface.xyz) < 1e-6) { return base; }
    let gain = textureLoad(response, ij, 0).rgb;
    if (all(gain <= vec3<f32>(0.0))) { return base; }

    let size = vec2<f32>(textureDimensions(depths));
    let ndc = pixel.xy / size * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0);
    let h = camera.inv_vp * vec4<f32>(ndc, depth, 1.0);
    if (h.w <= 0.0) { return base; }
    let p = h.xyz / h.w;
    let n = normalize(surface.xyz);
    let row_z = vec3<f32>(camera.vp[0].z, camera.vp[1].z, camera.vp[2].z);
    let row_w = vec3<f32>(camera.vp[0].w, camera.vp[1].w, camera.vp[2].w);
    let z_scale = length(row_z);
    let w_scale = length(row_w);
    if (z_scale <= 0.0) { return base; }
    var v = -row_z / z_scale;
    if (w_scale > 0.0) { v = normalize(camera.eye.xyz - p); }
    let nv = dot(n, v);
    if (nv <= 0.0) { return base; }
    let r = reflect(-v, n);
    var confidence = falling(cfg.fade.z, cfg.fade.w, surface.w)
                   * falling(cfg.angles.y, cfg.angles.z, clamp(dot(v, r), -1.0, 1.0));
    if (cfg.angles.x > 0.0) {
        confidence *= smoothstep(0.0, cfg.angles.x, nv);
    }
    if (confidence <= 0.0) { return base; }

    // March in world units by incrementing the homogeneous position. The origin
    // is reconstructed from this pixel, so its exact clip coordinate is known.
    let ray = Ray(vec4<f32>(ndc, depth, 1.0) / h.w,
                  camera.vp * vec4<f32>(r, 0.0), size, ij, z_scale, w_scale);
    // World-anchored continuous phase: small camera motion does not re-roll the first step.
    let jitter = 0.5 + 0.18 * sin(dot(p, vec3f(2.35, 3.17, 1.79)));
    var stride = cfg.march.y;
    var t = cfg.march.w + stride * jitter * cfg.jitter;
    var front = -1.0;
    var first = true;
    for (var i = 0u; i < cfg.steps && t < cfg.march.x; i++) {
        t += min(stride, cfg.march.x - t);
        stride = min(stride * cfg.march.z, cfg.march.x);
        var hit = probe(ray, t);
        if (hit.outside) { return base; }
        if (all(hit.pixel == ij)) { continue; }
        if (first && hit.delta >= 0.0) {
            // A coarse first stride can cross a nearby wall. Solve for exactly
            // one pixel of projected movement and demand an actual front sample.
            let slope = abs(ray.step_clip.xy - ndc * ray.step_clip.w) * size * 0.5;
            let denom = max(slope.x, slope.y) - ray.step_clip.w;
            if (denom > 0.0) {
                let near_t = max(cfg.march.w, ray.start.w / denom);
                if (near_t < t) {
                    let near_hit = probe(ray, near_t);
                    if (!near_hit.outside && any(near_hit.pixel != ij) && near_hit.delta < 0.0) {
                        front = near_t;
                    }
                }
            }
        }
        first = false;
        if (hit.delta < 0.0) {
            front = t;
            continue;
        }
        // Only refine a front-to-back crossing. Keep the behind endpoint, so a
        // foreground silhouette is rejected by the final one-sided slab test.
        if (front < 0.0) { continue; }
        var behind = t;
        for (var j = 0u; j < cfg.bisections; j++) {
            let mid = front + (behind - front) * 0.5;
            let sample_mid = probe(ray, mid);
            if (sample_mid.outside) { return base; }
            if (sample_mid.delta < 0.0) {
                front = mid;
            } else {
                hit = sample_mid;
                behind = mid;
            }
        }
        if (hit.delta < 0.0 || hit.delta >= cfg.fade.x) { return base; }
        let hit_normal = textureLoad(surfaces, hit.pixel, 0).xyz;
        if (dot(hit_normal, r) >= 0.0) { return base; }
        confidence *= edge_fade(hit.uv)
                    * falling(0.75 * cfg.march.x, cfg.march.x, behind)
                    * falling(0.5 * cfg.fade.x, cfg.fade.x, hit.delta);
        let filtered = gloss_filter(hit,surface.w,behind,ray,hit_normal);
        let weight = clamp(confidence * cfg.angles.w * filtered.w, 0.0, 1.0);
        let reflected = filtered.rgb;
        let previous = textureLoad(fallback, ij, 0).rgb;
        // Replace only the indirect specular contribution already in base.
        let rgb = base.rgb + (reflected - previous) * gain * weight;
        return vec4<f32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(65504.0)), base.a);
    }
    return base;
}
