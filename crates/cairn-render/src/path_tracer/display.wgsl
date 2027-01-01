// Edge-aware noise filter and output. Appended to frame.wgsl.
@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var<storage, read> light: array<vec4f>;
@group(0) @binding(2) var<storage, read> guides: array<Guide>;
@group(0) @binding(3) var previous: texture_2d<f32>;
@group(0) @binding(4) var<uniform> level: vec4u; // x: distance between taps

@vertex
fn full(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    return vec4f(f32((i << 1u) & 2u) * 2.0 - 1.0, f32(i & 2u) * 2.0 - 1.0, 0.0, 1.0);
}

fn at(p: vec2i) -> u32 { return u32(p.y) * frame.size.x + u32(p.x); }

fn luma(c: vec3f) -> f32 { return dot(c, vec3f(0.2126, 0.7152, 0.0722)); }

// The surface color to keep out of the filter. Dark and polished surfaces mostly show
// reflections, which a division by their color would only blow up.
fn texture_of(i: u32) -> vec3f { return 0.1 + 0.9 * guide_albedo(guides[i]); }

fn lit(i: u32) -> vec3f { return light[i].rgb / max(light[i].w, 1e-6) / texture_of(i); }

// Light without the texture of the surface, and the number of samples.
@fragment
fn split(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    let p = vec2i(pos.xy);
    let count = max(light[at(p)].w, 1.0);
    var c = lit(at(p));
    if (count < 256.0) {
        // A lone pixel brighter than all its neighbors is a stray sample.
        let size = vec2i(frame.size.xy);
        var limit = 0.0;
        for (var y = -1; y <= 1; y++) {
            for (var x = -1; x <= 1; x++) {
                let q = p + vec2i(x, y);
                if ((x == 0 && y == 0) || any(q < vec2i(0)) || any(q >= size)) { continue; }
                limit = max(limit, luma(lit(at(q))));
            }
        }
        c *= min(1.0, limit * (1.0 + count / 64.0) / max(luma(c), 1e-6));
    }
    return vec4f(c, count);
}

@fragment
fn smooth_light(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    let p = vec2i(pos.xy);
    let center = textureLoad(previous, p, 0);
    let g = guides[at(p)];
    if (g.distance < 0.0) { return center; }
    let n = oct_decode(g.normal);
    // Noise falls with the square root of the samples, and so does the allowed blur.
    // Beyond 32 samples it shrinks faster, as the filter also softens edges within a pixel.
    let tolerance = 3.0 / sqrt(center.w * max(center.w / 32.0, 1.0));
    let size = vec2i(frame.size.xy);
    let here = luma(center.rgb);
    var sum = center.rgb;
    var total = 1.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let q = p + vec2i(x, y) * i32(level.x);
            if ((x == 0 && y == 0) || any(q < vec2i(0)) || any(q >= size)) { continue; }
            let o = guides[at(q)];
            if (o.distance < 0.0) { continue; }
            let c = textureLoad(previous, q, 0).rgb;
            let there = luma(c);
            let depth = abs(o.distance - g.distance) / (0.02 * g.distance * f32(level.x));
            let bright = abs(there - here) / (tolerance * (0.5 * (there + here) + 0.1));
            let w = select(0.5, 0.25, x != 0 && y != 0)
                * pow(saturate(dot(n, oct_decode(o.normal))), 32.0) * exp(-depth - bright);
            sum += c * w;
            total += w;
        }
    }
    return vec4f(sum / total, center.w);
}

struct Output { @location(0) color: vec4f, @builtin(frag_depth) depth: f32 }

@fragment
fn present(@builtin(position) pos: vec4f) -> Output {
    let p = vec2i(pos.xy);
    let g = guides[at(p)];
    // The samples themselves have the cleanest edges. Fade to them as their noise fades.
    let clean = smoothstep(16.0, 160.0, light[at(p)].w);
    let color = mix(textureLoad(previous, p, 0).rgb, lit(at(p)), clean) * texture_of(at(p));
    if (g.distance < 0.0) { return Output(vec4f(color, 1.0), 1.0); }
    let ray = camera_ray(frame, pos.xy);
    let clip = frame.view_proj * vec4f(ray[0] + ray[1] * g.distance, 1.0);
    return Output(vec4f(color, 1.0), clamp(clip.z / clip.w, 0.0, 1.0));
}
