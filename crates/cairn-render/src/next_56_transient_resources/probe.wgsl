// Headless test only. The pooled uniform supplies width, height and palette.
// A changed sky tests rewriting the same allocation. The wider last panel
// checks that the resized target still renders a circular sun.
@group(0) @binding(0) var<uniform> params: vec4f;

@vertex
fn triangle(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    return vec4f(vec2f(f32((i << 1u) & 2u), f32(i & 2u)) * 2.0 - 1.0, 0.0, 1.0);
}

fn hash(p: vec2f) -> f32 {
    return fract(sin(dot(p, vec2f(73.39, 43.17))) * 43758.5453);
}

fn ridge(x: f32) -> f32 {
    var r = 0.0;
    var weight = 0.18;
    var t = x * 3.2;
    for (var i = 0; i < 7; i++) {
        r += weight * mix(hash(vec2f(floor(t), 1.0)), hash(vec2f(floor(t) + 1.0, 1.0)), fract(t));
        weight *= 0.50;
        t = t * 2.21 + 19.0;
    }
    return r;
}

fn stone(p: vec2f, center: vec2f, radius: vec2f, slope: f32) -> f32 {
    let v = p - center;
    let q = abs(vec2f(v.x, v.y + slope * v.x) / radius);
    return 1.0 - smoothstep(0.93, 1.07, dot(q * q, q));
}

@fragment
fn landscape(@builtin(position) pixel: vec4f) -> @location(0) vec4f {
    let p = vec2f((pixel.x - params.x * 0.5) / params.y, 1.0 - pixel.y / params.y);
    let sunset = select(0.0, 1.0, params.z == 1.0);
    let night = step(1.5, params.z);
    let sky = mix(mix(vec3f(0.09, 0.52, 0.69), vec3f(0.31, 0.20, 0.44), sunset), vec3f(0.027, 0.059, 0.19), night);
    let horizon = mix(mix(vec3f(1.0, 0.91, 0.68), vec3f(1.0, 0.47, 0.23), sunset), vec3f(0.28, 0.66, 0.84), night);
    let ink = mix(mix(vec3f(0.015, 0.15, 0.20), vec3f(0.13, 0.067, 0.17), sunset), vec3f(0.016, 0.038, 0.115), night);
    let light = mix(vec3f(1.0, 0.975, 0.79), vec3f(0.85, 0.98, 1.0), night);
    let sun = vec2f(0.135, 0.75 - 0.115 * sunset);
    let lake = p.y < 0.41;
    let wave = hash(floor(pixel.xy / vec2f(14.0, 2.0))) - 0.5;
    let y = 0.41 + abs(p.y - 0.41) + select(0.0, 0.018 * wave, lake);
    let d = distance(vec2f(p.x, y), sun);
    var color = mix(horizon, sky, smoothstep(0.45, 1.0, y));
    color += 0.22 * exp(-7.0 * d) * light;
    color += night * step(0.9985, hash(floor(pixel.xy))) * smoothstep(0.58, 0.95, y);
    color = mix(color, light, 1.0 - smoothstep(0.088, 0.091, d));
    for (var i = 0; i < 4; i++) {
        let k = f32(i);
        let h = 0.41 + (1.0 - k * 0.275) * (0.48 * abs(p.x - 0.11) + ridge(p.x + 6.7 * k));
        let rock = mix(ink, horizon, 0.59 - 0.145 * k);
        color = mix(color, rock, 1.0 - smoothstep(h, h + 0.003, y));
    }
    if lake {
        color = mix(color, ink, 0.43) + 0.068 * wave;
        let glint = exp(-abs(p.x - sun.x + wave * 0.14) * 21.0) * step(0.03, wave);
        color = mix(color, light, glint * 0.89);
    }
    let bank = 0.064 + 0.14 * exp(-15.0 * pow(abs(p.x + 0.23), 2.0)) + 0.13 * ridge(p.x);
    let q = p - vec2f(-0.19, 0.217);
    var mask = 1.0 - smoothstep(bank, bank + 0.003, p.y);
    mask = max(mask, stone(q, vec2f(0.0, 0.022), vec2f(0.123, 0.044), 0.045));
    mask = max(mask, stone(q, vec2f(-0.009, 0.092), vec2f(0.090, 0.031), -0.06));
    mask = max(mask, stone(q, vec2f(0.005, 0.148), vec2f(0.063, 0.028), 0.06));
    mask = max(mask, stone(q, vec2f(0.0, 0.193), vec2f(0.041, 0.020), -0.02));
    mask = max(mask, stone(q, vec2f(-0.006, 0.226), vec2f(0.020, 0.014), 0.15));
    return vec4f(mix(color, ink * 0.55, mask) + 0.012 * (hash(pixel.xy) - 0.5), 1.0);
}
