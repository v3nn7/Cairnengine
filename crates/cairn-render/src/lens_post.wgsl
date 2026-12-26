// Depth of field, camera motion blur and lens geometry on scene-linear HDR.
struct Lens {
    clip_to_world: mat4x4f,
    world_to_previous: mat4x4f,
    eye: vec4f,       // xyz, w = depth-of-field radius in pixels
    forward: vec4f,   // xyz, w = motion blur strength
    focus: vec4f,     // distance, sharp half-range, distortion, chromatic aberration
}
@group(0) @binding(0) var scene: texture_2d<f32>;
@group(0) @binding(1) var linear_clamp: sampler;
@group(0) @binding(2) var<uniform> lens: Lens;
@group(0) @binding(3) var depth: texture_depth_2d;

struct VsOut {
    @builtin(position) clip: vec4f,
    @location(0) uv: vec2f,
}
@vertex
fn vs(@builtin(vertex_index) index: u32) -> VsOut {
    let xy = vec2f(f32((index << 1u) & 2u), f32(index & 2u));
    return VsOut(vec4f(xy * 2.0 - 1.0, 0.0, 1.0), vec2f(xy.x, 1.0 - xy.y));
}

fn world_at(uv: vec2f) -> vec3f {
    let size = vec2i(textureDimensions(depth));
    let d = textureLoad(depth, clamp(vec2i(uv * vec2f(size)), vec2i(0), size - 1), 0);
    let p = lens.clip_to_world * vec4f(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, d, 1.0);
    return p.xyz / p.w;
}
fn view_distance(uv: vec2f) -> f32 {
    return dot(world_at(uv) - lens.eye.xyz, lens.forward.xyz);
}

// 0 inside the sharp zone, 1 at full blur.
fn defocus(distance: f32) -> f32 {
    let outside = abs(distance - lens.focus.x) - lens.focus.y;
    return smoothstep(0.0, max(lens.focus.x * 0.75, 0.5), outside);
}

@fragment
fn depth_of_field(in: VsOut) -> @location(0) vec4f {
    let pixel = 1.0 / vec2f(textureDimensions(scene));
    let center = textureSampleLevel(scene, linear_clamp, in.uv, 0.0);
    let center_distance = view_distance(in.uv);
    let center_blur = defocus(center_distance);
    var sum = center.rgb;
    var weight = 1.0;
    const SAMPLES = 48u;
    for (var i = 1u; i <= SAMPLES; i++) {
        // Golden-angle spiral: even disc coverage without a visible pattern.
        let radius = lens.eye.w * sqrt(f32(i) / f32(SAMPLES));
        let angle = f32(i) * 2.3999632;
        let uv = in.uv + vec2f(cos(angle), sin(angle)) * radius * pixel;
        let distance = view_distance(uv);
        var blur = defocus(distance);
        if distance > center_distance {
            // A blurred background must not leak over a sharp foreground.
            blur = min(blur, center_blur);
        }
        let reach = blur * lens.eye.w;
        let w = smoothstep(radius - 1.0, radius + 1.0, reach);
        // Bounded, so one firefly does not paint a whole disc.
        sum += min(textureSampleLevel(scene, linear_clamp, uv, 0.0).rgb, vec3f(64.0)) * w;
        weight += w;
    }
    return vec4f(sum / weight, center.a);
}

@fragment
fn motion_blur(in: VsOut) -> @location(0) vec4f {
    let center = textureSampleLevel(scene, linear_clamp, in.uv, 0.0);
    let world = world_at(in.uv);
    let previous = lens.world_to_previous * vec4f(world, 1.0);
    if previous.w <= 1e-4 {
        return center;
    }
    let old = previous.xy / previous.w * vec2f(0.5, -0.5) + 0.5;
    // Objects held right in front of the camera move with it.
    let held = smoothstep(0.6, 1.5, distance(world, lens.eye.xyz));
    var velocity = (in.uv - old) * lens.forward.w * held;
    let speed = length(velocity);
    if speed < 0.0005 {
        return center;
    }
    velocity *= min(1.0, 0.05 / speed);
    var sum = vec3f(0.0);
    const SAMPLES = 12;
    for (var i = 0; i < SAMPLES; i++) {
        let t = (f32(i) + 0.5) / f32(SAMPLES) - 0.5;
        sum += textureSampleLevel(scene, linear_clamp, in.uv + velocity * t, 0.0).rgb;
    }
    return vec4f(sum / f32(SAMPLES), center.a);
}

// Radius is 1 at the corners, and the result never leaves the image.
fn warp(p: vec2f) -> vec2f {
    let k = lens.focus.z * 0.35;
    return p * (1.0 + k * dot(p, p) * 0.5) / (1.0 + max(k, 0.0));
}

@fragment
fn lens_geometry(in: VsOut) -> @location(0) vec4f {
    let p = warp(in.uv * 2.0 - 1.0);
    let shift = p * dot(p, p) * lens.focus.w * 0.008;
    let red = textureSampleLevel(scene, linear_clamp, (p + shift) * 0.5 + 0.5, 0.0).r;
    let mid = textureSampleLevel(scene, linear_clamp, p * 0.5 + 0.5, 0.0);
    let blue = textureSampleLevel(scene, linear_clamp, (p - shift) * 0.5 + 0.5, 0.0).b;
    return vec4f(red, mid.g, blue, mid.a);
}
