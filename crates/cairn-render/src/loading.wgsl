// The loading screen: a cairn that grows stone by stone, over a progress line.
struct Loading { size: vec2f, time: f32, done: f32 }
@group(0) @binding(0) var<uniform> loading: Loading;

@vertex
fn full(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    return vec4f(f32((i << 1u) & 2u) * 2.0 - 1.0, f32(i & 2u) * 2.0 - 1.0, 0.0, 1.0);
}

fn noise(p: vec2f) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let h = fract(sin(vec4f(dot(i, vec2f(127.1, 311.7)), dot(i + vec2f(1.0, 0.0), vec2f(127.1, 311.7)),
        dot(i + vec2f(0.0, 1.0), vec2f(127.1, 311.7)), dot(i + vec2f(1.0), vec2f(127.1, 311.7)))) * 43758.5453);
    return mix(mix(h.x, h.y, u.x), mix(h.z, h.w, u.x), u.y);
}

// Distance to a rounded, slightly tilted stone.
fn stone(p: vec2f, half_size: vec2f, tilt: f32) -> f32 {
    let c = cos(tilt);
    let s = sin(tilt);
    let q = abs(vec2f(c * p.x + s * p.y, c * p.y - s * p.x)) - half_size + half_size.y * 0.92;
    return length(max(q, vec2f(0.0))) + min(max(q.x, q.y), 0.0) - half_size.y * 0.92;
}

@fragment
fn screen(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    let size = loading.size;
    let time = loading.time;
    // Design units: 720 high, origin in the center.
    let scale = 720.0 / min(size.y, size.x * 0.8);
    let p = (pos.xy - size * 0.5) * scale;
    let px = scale;
    let fade_in = smoothstep(0.0, 0.35, time);

    // Night air with a slow mist around the cairn.
    var color = mix(vec3f(0.0065, 0.0095, 0.0150), vec3f(0.0022, 0.0030, 0.0050), smoothstep(-320.0, 380.0, p.y));
    let mist = noise(p * 0.006 + vec2f(time * 0.05, 0.0)) * noise(p * 0.013 - vec2f(time * 0.035, time * 0.01));
    let glow = exp(-dot(p - vec2f(0.0, -40.0), p - vec2f(0.0, -40.0)) / 46000.0);
    color += vec3f(0.010, 0.030, 0.026) * glow * (0.55 + 0.9 * mist);

    // Five stones, from the ground up. Each one settles when its share is done.
    let widths = array<f32, 5>(112.0, 88.0, 66.0, 46.0, 27.0);
    let heights = array<f32, 5>(21.0, 18.5, 16.0, 13.5, 11.5);
    let shifts = array<f32, 5>(0.0, -7.0, 6.0, -3.0, 2.0);
    let tilts = array<f32, 5>(0.0, 0.035, -0.045, 0.05, -0.03);
    var y = 62.0;
    for (var i = 0; i < 5; i++) {
        let from_share = f32(i) * 0.19;
        let settled = smoothstep(from_share, from_share + 0.16, loading.done);
        let ease = 1.0 - (1.0 - settled) * (1.0 - settled);
        y -= heights[i];
        let q = p - vec2f(shifts[i], y - 46.0 * (1.0 - ease));
        let d = stone(q, vec2f(widths[i], heights[i]), tilts[i] * ease);
        y -= heights[i] + 1.5;
        // The empty place of a stone that is still missing.
        let outline = 1.0 - smoothstep(0.6 * px, 1.7 * px, abs(stone(p - vec2f(shifts[i], y + heights[i] + 1.5), vec2f(widths[i], heights[i]) - 1.0, tilts[i])));
        color += vec3f(0.006, 0.014, 0.013) * outline * (1.0 - settled);
        let inside = 1.0 - smoothstep(-0.5 * px, 0.7 * px, d);
        let light = clamp(0.62 - q.y / heights[i] * 0.42 - q.x / widths[i] * 0.10, 0.0, 1.2);
        let grain = 0.90 + 0.16 * noise(q * 0.22 + f32(i) * 17.0);
        let tone = mix(vec3f(0.050, 0.185, 0.145), vec3f(0.180, 0.620, 0.470), f32(i) / 4.0);
        color = mix(color, tone * light * grain, inside * ease);
    }

    // Progress line with a moving gleam.
    let bar = p - vec2f(0.0, 128.0);
    let half_width = 150.0;
    let d = length(vec2f(max(abs(bar.x) - half_width, 0.0), bar.y)) - 2.0;
    let track = 1.0 - smoothstep(-0.5 * px, 0.6 * px, d);
    let filled = 1.0 - smoothstep(-0.5 * px, 0.5 * px, bar.x + half_width - 2.0 * half_width * loading.done);
    let gleam = exp(-pow((bar.x + half_width - 2.0 * half_width * fract(time * 0.55)) / 34.0, 2.0));
    color = mix(color, vec3f(0.016, 0.022, 0.030), track);
    color = mix(color, vec3f(0.155, 0.600, 0.445) * (0.85 + 0.9 * gleam), track * filled);
    // Below one display step, against bands in the dark gradient.
    color += (fract(52.9829189 * fract(dot(pos.xy, vec2f(0.06711056, 0.00583715)))) - 0.5) * 0.0006;
    return vec4f(max(color, vec3f(0.0)) * fade_in, 1.0);
}
