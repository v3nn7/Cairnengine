// All colors here are unexposed, scene-linear Rgba16Float.
struct Settings {
    threshold: f32,
    knee: f32,
    intensity: f32,
    scatter: f32,
    signal_limit: vec4f,
}

@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var linear_sampler: sampler;
@group(0) @binding(2) var<uniform> settings: Settings;
@group(0) @binding(3) var scene: texture_2d<f32>;

struct Vertex {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
}

@vertex
fn fullscreen(@builtin(vertex_index) index: u32) -> Vertex {
    let xy = vec2f(f32((index << 1u) & 2u), f32(index & 2u));
    return Vertex(vec4f(xy * 2.0 - 1.0, 0.0, 1.0), vec2f(xy.x, 1.0 - xy.y));
}

// Replace only non-finite components, including half-float infinities.
// Integer tests avoid relying on floating-point comparisons against NaN.
fn finite_rgb(c: vec3f) -> vec3f {
    let exponent = bitcast<vec3u>(c) & vec3u(0x7f800000u);
    return select(c, vec3f(0.0), exponent == vec3u(0x7f800000u));
}

fn extract_light(rgb: vec3f) -> vec3f {
    let c = max(finite_rgb(rgb), vec3f(0.0));
    let y = dot(c, vec3f(0.2126, 0.7152, 0.0722));
    let d = y - settings.threshold;
    let k = settings.knee;
    var excess = max(d, 0.0);
    if abs(d) < k {
        // Quadratic with matching value and slope at both endpoints.
        // The strict inequality also handles k = 0 without division.
        let t = 0.5 * (1.0 + d / k);
        excess = k * t * t;
    }
    let peak = max(c.r, max(c.g, c.b));
    let scale = min(excess / max(y, 1e-10), settings.signal_limit.x / max(peak, 1e-10));
    return c * min(scale, 1.0);
}

fn bright(p: vec2i) -> vec3f {
    return extract_light(textureLoad(source, p, 0).rgb);
}

@fragment
fn prefilter(v: Vertex) -> @location(0) vec4f {
    let size = textureDimensions(source);
    let p = vec2i(v.position.xy);
    let base = 2 * p;
    // Threshold BEFORE averaging so that isolated highlights survive.
    if all(size % vec2u(2u) == vec2u(0u)) {
        let sum = bright(base) + bright(base + vec2i(1, 0))
                + bright(base + vec2i(0, 1)) + bright(base + vec2i(1, 1));
        return vec4f(0.25 * sum, 1.0);
    }

    // Exact box coverage for odd axes. An output cell covers 2 - 1/N
    // source pixels with N = ceil(size / 2), straddling at most three.
    let n = (size + vec2u(1u)) / vec2u(2u);
    let loss = vec2f(size % vec2u(2u)) / vec2f(n);
    let left = vec2f(p) * loss;
    let right = vec2f(1.0) - vec2f(p + vec2i(1)) * loss;
    let wx = vec3f(left.x, 1.0, right.x);
    let wy = vec3f(left.y, 1.0, right.y);
    // Accumulate differences so a uniform field has exactly zero residual
    // even when fractional weights cannot be represented exactly.
    let center = bright(base);
    var residual = vec3f(0.0);
    for (var j = 0; j < 3; j++) {
        for (var i = 0; i < 3; i++) {
            let weight = wx[i] * wy[j];
            if weight > 0.0 && (i != 1 || j != 1) {
                let q = clamp(base + vec2i(i - 1, j - 1), vec2i(0), vec2i(size) - vec2i(1));
                residual += (bright(q) - center) * weight;
            }
        }
    }
    let area = (2.0 - loss.x) * (2.0 - loss.y);
    return vec4f(max(center + residual / area, vec3f(0.0)), 1.0);
}

// Symmetric four-tap bilinear kernel. All accesses clamp to the edge.
fn filtered(uv: vec2f, radius: f32) -> vec3f {
    let step = vec2f(radius) / vec2f(textureDimensions(source));
    let diagonal = vec2f(step.x, -step.y);
    let sum = textureSampleLevel(source, linear_sampler, uv - step, 0.0).rgb
            + textureSampleLevel(source, linear_sampler, uv + step, 0.0).rgb
            + textureSampleLevel(source, linear_sampler, uv - diagonal, 0.0).rgb
            + textureSampleLevel(source, linear_sampler, uv + diagonal, 0.0).rgb;
    return 0.25 * sum;
}

@fragment
fn reduce(v: Vertex) -> @location(0) vec4f {
    return vec4f(filtered(v.uv, 0.75), 1.0);
}

@fragment
fn reconstruct(v: Vertex) -> @location(0) vec4f {
    // RGB hardware blending computes mix(fine, blurred_coarse, scatter).
    // The fine texture is loaded as a color attachment, never sampled here.
    return vec4f(filtered(v.uv, 0.5), settings.scatter);
}

@fragment
fn composite(v: Vertex) -> @location(0) vec4f {
    let original = textureLoad(scene, vec2i(v.position.xy), 0);
    let base = finite_rgb(original.rgb);
    // Move a fraction of the extracted light into the halo. A constant
    // field has zero delta regardless of the number of scales or camera EV.
    let delta = filtered(v.uv, 0.5) - extract_light(base);
    let rgb = base + settings.intensity * delta;
    return vec4f(clamp(rgb, vec3f(-65504.0), vec3f(65504.0)), original.a);
}
