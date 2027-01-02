// Both pipelines share this uniform. Motion and history live on a stable pixel
// grid. Only scene rasterization uses the Halton offset (screen y points down).
struct Params {
    raster_vp: mat4x4f,
    previous_vp: mat4x4f,
    previous_from_clip: mat4x4f,
    sky_from_clip: mat4x4f,
    raster: vec4f,         // width, height, jitter in screen pixels
    depth_terms: vec4f,    // projection [2].zw and [3].zw
    filter_params: vec4f,  // gamma, base blend, max blend, motion scale
    flags: vec4u,          // history valid, rigid pass written, orthographic, stationary or soft (2)
}

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var scene: texture_2d<f32>;
@group(0) @binding(2) var depth: texture_depth_2d;
@group(0) @binding(3) var motion: texture_2d<f32>;
@group(0) @binding(4) var history: texture_2d<f32>;

struct MotionVertex {
    @builtin(position) @invariant raster: vec4f,
    @location(0) previous: vec4f,
}

@vertex
fn rigid_vs(
    @location(0) position: vec3f,
    @location(2) m0: vec4f, @location(3) m1: vec4f,
    @location(4) m2: vec4f, @location(5) m3: vec4f,
    @location(8) p0: vec4f, @location(9) p1: vec4f,
    @location(10) p2: vec4f, @location(11) p3: vec4f,
) -> MotionVertex {
    let local = vec4f(position, 1.0);
    // Match vs_main's multiplication order for the read-only Equal depth test.
    let world = mat4x4f(m0, m1, m2, m3) * local;
    let old_world = mat4x4f(p0, p1, p2, p3) * local;
    return MotionVertex(params.raster_vp * world, params.previous_vp * old_world);
}

// Positive eye-space distance, for RH [0,1] perspective and orthographic cameras.
// Sky has a distinct sentinel. Zero means an unusable depth, never a match.
fn distance_at(z: f32) -> f32 {
    let d = params.depth_terms;
    let distance = (z * d.w - d.z) / (z * d.y - d.x);
    return select(0.0, distance, distance > 0.0 && distance <= 65504.0);
}

const INVALID_MOTION = vec4f(0.0, 0.0, 0.0, -1.0);

// xy = previous minus current in pixels, z = expected previous linear depth.
// Divide AFTER perspective-correct interpolation. A zero previous model is
// a newly visible instance, so never fall back to static camera motion for it.
fn make_motion(old: vec4f, pixel: vec2f, sky: bool) -> vec4f {
    if !(old.w > 0.000001) || (!sky && !(old.z >= 0.0 && old.z < old.w)) {
        return INVALID_MOTION;
    }
    let ndc = old.xyz / old.w;
    let old_pixel = (ndc.xy * vec2f(0.5, -0.5) + 0.5) * params.raster.xy;
    let delta = old_pixel - (pixel - params.raster.zw);
    if !all(abs(delta) <= params.raster.xy) {
        return INVALID_MOTION;
    }
    if sky {
        return vec4f(delta, -1.0, 1.0);
    }
    return vec4f(delta, distance_at(ndc.z), 1.0);
}

@fragment
fn rigid_fs(v: MotionVertex) -> @location(0) vec4f {
    return make_motion(v.previous, v.raster.xy, false);
}

@vertex
fn fullscreen(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let xy = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4f(xy * 2.0 - 1.0, 0.0, 1.0);
}

fn motion_at(pixel: vec2f, z: f32) -> vec4f {
    if params.flags.y != 0u {
        let rigid = textureLoad(motion, vec2i(pixel), 0);
        if rigid.w != 0.0 {
            return rigid;
        }
    }
    let uv = (pixel - params.raster.zw) / params.raster.xy;
    let clip = vec4f(uv * vec2f(2.0, -2.0) + vec2f(-1.0, 1.0), z, 1.0);
    if z >= 1.0 {
        // Orthographic sky rays are parallel. Keep them out of temporal history.
        if params.flags.z != 0u {
            return INVALID_MOTION;
        }
        return make_motion(params.sky_from_clip * clip, pixel, true);
    }
    return make_motion(params.previous_from_clip * clip, pixel, false);
}

fn same_surface(actual: f32, expected: f32) -> bool {
    if expected < 0.0 {
        return actual < 0.0;
    }
    // Distance in world units. A small absolute floor handles near geometry.
    return expected > 0.0 && actual > 0.0
        && abs(actual - expected) <= max(0.002, 0.01 * expected);
}

fn surface_depth(p: vec2i) -> f32 {
    let z = textureLoad(depth, p, 0);
    if z >= 1.0 {
        return -1.0;
    }
    return distance_at(z);
}

// With the camera, IDs and transforms unchanged, the Halton sample can cross
// a silhouette in either direction. Require BOTH surfaces to be present on
// BOTH frames in a one-pixel cross. Never relax depth tests during motion.
fn stationary_history(p: vec2i, distance: f32) -> vec4f {
    let old = textureLoad(history, p, 0);
    if same_surface(old.a, distance) {
        return vec4f(old.rgb, 1.0);
    }
    let offsets = array(vec2i(0, -1), vec2i(-1, 0), vec2i(1, 0), vec2i(0, 1));
    var old_still_visible = false;
    var new_was_visible = false;
    for (var k = 0; k < 4; k++) {
        let q = clamp(p + offsets[k], vec2i(0), vec2i(params.raster.xy) - 1);
        old_still_visible = old_still_visible || same_surface(surface_depth(q), old.a);
        new_was_visible = new_was_visible || same_surface(textureLoad(history, q, 0).a, distance);
    }
    return select(vec4f(0.0), vec4f(old.rgb, 1.0), old_still_visible && new_was_visible);
}

// A single filtered depth test can admit a foreground sample mixed into the
// background. Test every bilinear tap before admitting any of its radiance.
fn gather_history(pixel: vec2f, expected: f32) -> vec4f {
    let size = params.raster.xy;
    if !(all(pixel >= vec2f(0.0)) && all(pixel < size)) {
        return vec4f(0.0);
    }
    let coord = pixel - 0.5;
    let origin = vec2i(floor(coord));
    let fraction = fract(coord);
    var result = vec4f(0.0);
    for (var y = 0; y <= 1; y++) {
        for (var x = 0; x <= 1; x++) {
            let offset = vec2i(x, y);
            let q = origin + offset;
            let weight = 1.0 - abs(vec2f(offset) - fraction);
            if all(q >= vec2i(0)) && all(q < vec2i(size)) {
                let tap = textureLoad(history, q, 0);
                if same_surface(tap.a, expected) {
                    result += vec4f(tap.rgb, 1.0) * weight.x * weight.y;
                }
            }
        }
    }
    return result;
}

fn ycocg(c: vec3f) -> vec3f {
    let half_rb = 0.25 * (c.r + c.b);
    return vec3f(half_rb + 0.5 * c.g, 0.5 * (c.r - c.b), 0.5 * c.g - half_rb);
}

// GPU counterpart of taa::variance_clip_ycocg. Intersect the variance box
// with the observed range, then clip along the direction from its center.
fn clip_history(previous: vec3f, p: vec2i, current: vec3f, gamma: f32) -> vec3f {
    let limit = vec2i(params.raster.xy) - 1;
    let center = ycocg(current);
    var lo = center;
    var hi = center;
    var sum = vec3f(0.0);
    var squares = vec3f(0.0);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let q = clamp(p + vec2i(x, y), vec2i(0), limit);
            let color = ycocg(textureLoad(scene, q, 0).rgb);
            lo = min(lo, color);
            hi = max(hi, color);
            // Accumulate around the center to keep low-contrast HDR detail.
            let diff = color - center;
            sum += diff;
            squares += diff * diff;
        }
    }
    let offset = sum / 9.0;
    let mean = center + offset;
    let sigma = sqrt(max(squares / 9.0 - offset * offset, vec3f(0.0)));
    let radius = gamma * sigma;
    lo = max(lo, mean - radius);
    hi = min(hi, mean + radius);
    let mid = 0.5 * (lo + hi);
    let extent = 0.5 * (hi - lo);
    let delta = select(vec3f(0.0), ycocg(previous) - mid, extent > vec3f(1e-6));
    let ratio = abs(delta) / max(extent, vec3f(1e-6));
    let c = mid + delta / max(1.0, max(ratio.x, max(ratio.y, ratio.z)));
    let rgb = vec3f(c.x + c.y - c.z, c.x + c.z, c.x - c.y - c.z);
    return clamp(rgb, vec3f(0.0), vec3f(65504.0));
}

// Five bilinear taps of a Catmull-Rom filter keep repeated resampling sharp.
fn sharp_history(pixel: vec2f) -> vec3f {
    let size = params.raster.xy;
    let center = floor(pixel - 0.5) + 0.5;
    let f = pixel - center;
    let w0 = f * (-0.5 + f * (1.0 - 0.5 * f));
    let w1 = 1.0 + f * f * (-2.5 + 1.5 * f);
    let w2 = f * (0.5 + f * (2.0 - 1.5 * f));
    let w3 = f * f * (-0.5 + 0.5 * f);
    let w = array(w0, w1, w2, w3);
    var sum = vec3f(0.0);
    var total = 0.0;
    for (var y = 0; y < 4; y++) {
        for (var x = 0; x < 4; x++) {
            // The corners hardly count.
            if (x == 0 || x == 3) && (y == 0 || y == 3) { continue; }
            let q = clamp(vec2i(center) + vec2i(x, y) - 1, vec2i(0), vec2i(size) - 1);
            let k = w[x].x * w[y].y;
            sum += textureLoad(history, q, 0).rgb * k;
            total += k;
        }
    }
    return max(sum / total, vec3f(0.0));
}

fn luminance(c: vec3f) -> f32 {
    return dot(c, vec3f(0.2126, 0.7152, 0.0722));
}

// Leaves, grass and water never show the same surface twice in a pixel, so history cannot
// be matched by depth. The colors around the pixel decide instead.
fn soft_resolve(pos: vec2f, source: vec4f) -> vec3f {
    let p = vec2i(pos);
    let limit = vec2i(params.raster.xy) - 1;
    // Follow the nearest surface around, or the rim of a moving object would stay behind.
    var nearest = p;
    var z = 1.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let q = clamp(p + vec2i(x, y), vec2i(0), limit);
            let d = textureLoad(depth, q, 0);
            if d < z { z = d; nearest = q; }
        }
    }
    let velocity = motion_at(vec2f(nearest) + 0.5, z);
    let back = pos + velocity.xy;
    if params.flags.x == 0u || velocity.w <= 0.0 || any(back < vec2f(0.0)) || any(back >= params.raster.xy) {
        return source.rgb;
    }
    // Tight limits: swaying leaves would smear otherwise.
    let old = clip_history(sharp_history(back), p, source.rgb, 0.8);
    let speed = length(velocity.xy);
    var alpha = mix(0.09, 0.20, 1.0 - exp(-0.12 * speed));
    // Small things that move on their own ask for more of the present.
    alpha = max(alpha, 1.0 - source.a);
    // A bright flicker counts less than its surroundings.
    let now = alpha / (1.0 + luminance(source.rgb));
    let past = (1.0 - alpha) / (1.0 + luminance(old));
    return (source.rgb * now + old * past) / (now + past);
}

struct Output {
    @location(0) color: vec4f,
    @location(1) saved: vec4f,
}

@fragment
fn resolve(@builtin(position) pos: vec4f) -> Output {
    let p = vec2i(pos.xy);
    let source = textureLoad(scene, p, 0);
    let distance = surface_depth(p);
    var color = source.rgb;
    if params.flags.w == 2u {
        color = soft_resolve(pos.xy, source);
        return Output(vec4f(color, 1.0), vec4f(color, distance));
    }
    if params.flags.x != 0u && distance != 0.0 {
        var old = vec4f(0.0);
        var speed = 0.0;
        if params.flags.w != 0u {
            old = stationary_history(p, distance);
        } else {
            let velocity = motion_at(pos.xy, textureLoad(depth, p, 0));
            if velocity.w > 0.0 {
                old = gather_history(pos.xy + velocity.xy, velocity.z);
                speed = length(velocity.xy);
            }
        }
        if old.a > 0.001 {
            let clipped = clip_history(old.rgb / old.a, p, source.rgb, params.filter_params.x);
            let f = params.filter_params;
            let alpha = mix(f.y, f.z, 1.0 - exp(-speed * f.w));
            color = mix(color, clipped, (1.0 - alpha) * min(old.a, 1.0));
        }
    }
    return Output(vec4f(color, source.a), vec4f(color, distance));
}
