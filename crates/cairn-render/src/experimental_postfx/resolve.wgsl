// Both branches return linear display RGB. Only the final store applies sRGB.
struct Params {
    gain: f32,          // 0 = already mapped, otherwise 2^EV
    aa: f32,            // 0 = off, positive = tangent, negative = fast approximate
    encode_srgb: f32,   // 1 only on plain UNORM presentation targets
    sharpen: f32,     // original contrast-adaptive sharpening; 0 = off
}

@group(0) @binding(0) var scene: texture_2d<f32>;
@group(0) @binding(1) var<uniform> params: Params;
const LUMA = vec3f(0.2126, 0.7152, 0.0722);

@vertex
fn fullscreen(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    let xy = vec2f(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4f(xy * 2.0 - 1.0, 0.0, 1.0);
}

fn display_rgb(rgb: vec3f) -> vec3f {
    if params.gain == 0.0 {
        return saturate(rgb);
    }

    // Scale all three channels by F(Y)/Y. The toe meets black, F(0.18)
    // is close to Cairn's old fit, and the shoulder approaches 1 from below.
    let c = max(rgb, vec3f(0.0)) * params.gain;
    let y = dot(c, LUMA);
    let scale = (y + 0.04) / (y * (y + 0.25) + 0.071);
    let gray = y * scale;
    let chroma = (c - vec3f(y)) * scale;

    // Compress only excess chroma along a constant-luminance line. The knee
    // begins 70% of the way to the gamut boundary and has unit slope there.
    let peak = max(chroma.r, max(chroma.g, chroma.b));
    let room = max(1.0 - gray, 0.0);
    let excess = max(peak - 0.7 * room, 0.0);
    let removed = excess * excess / max(excess + 0.3 * room, 1e-6);
    let saturation = 1.0 - removed / max(peak, 1e-6);
    return saturate(vec3f(gray) + chroma * saturation);
}

fn tap(p: vec2i, limit: vec2i) -> vec3f {
    return display_rgb(textureLoad(scene, clamp(p, vec2i(0), limit), 0).rgb);
}

fn perceptual(rgb: vec3f) -> f32 {
    return sqrt(dot(rgb, LUMA));
}

fn spatial_aa(p: vec2i, center: vec3f) -> vec3f {
    if params.aa == 0.0 {
        return center;
    }
    let limit = vec2i(textureDimensions(scene)) - vec2i(1);
    let north = tap(p + vec2i(0, -1), limit);
    let south = tap(p + vec2i(0,  1), limit);
    let west  = tap(p + vec2i(-1, 0), limit);
    let east  = tap(p + vec2i( 1, 0), limit);
    let m = perceptual(center);
    let n = perceptual(north);
    let s = perceptual(south);
    let w = perceptual(west);
    let e = perceptual(east);
    let high = max(m, max(max(n, s), max(w, e)));
    let low = min(m, min(min(n, s), min(w, e)));
    let cross_span = high - low;
    let threshold = max(0.035, 0.10 * high);
    if cross_span <= threshold {
        return center;
    }

    // Fast approximate AA: 5 total loads; shade only mixed-axis edge coverage
    // and isolated subpixel contrast. Preserve perfectly axis-aligned edges
    // and one-pixel straight strokes. This is Cairn's original filter, not an
    // implementation of the official NVIDIA FXAA reference shader.
    if params.aa < 0.0 {
        let gradients = abs(vec2f(e-w,s-n));
        let slope = min(gradients.x,gradients.y) / max(max(gradients.x,gradients.y),1e-5);
        let local_mean = 0.25 * (n+s+w+e);
        let subpixel = smoothstep(0.10,0.50,abs(local_mean-m)/cross_span);
        let nearest = min(min(abs(n-m),abs(s-m)),min(abs(w-m),abs(e-m)));
        let isolated = smoothstep(0.70,0.95,nearest/cross_span);
        let diagonal = smoothstep(0.04,0.65,slope);
        let contrast = smoothstep(threshold,2.0*threshold,cross_span);
        let coverage = -params.aa * contrast * subpixel * max(0.28*diagonal,0.14*isolated);
        return mix(center,0.25*(north+south+west+east),coverage);
    }

    let nw = tap(p + vec2i(-1, -1), limit);
    let ne = tap(p + vec2i( 1, -1), limit);
    let sw = tap(p + vec2i(-1,  1), limit);
    let se = tap(p + vec2i( 1,  1), limit);
    let a = perceptual(nw);
    let b = perceptual(ne);
    let c = perceptual(sw);
    let d = perceptual(se);

    // Include the corners when normalizing gradients. A diagonal glint
    // outside the cross's range should not steer a weaker local edge.
    let span = max(high, max(max(a, b), max(c, d)))
             - min(low, min(min(a, b), min(c, d)));

    // Sobel normal. Evaluate a symmetric bilinear pair half a texel
    // along its tangent using the nine taps we already have.
    let g = vec2f(b + d - a - c + 2.0 * (e - w),
                  c + d - a - b + 2.0 * (s - n));
    let strength = max(abs(g.x), abs(g.y));
    let t = 0.5 * abs(g.yx) / max(strength, 1e-6);
    let diag = select(nw + se, ne + sw, g.x * g.y > 0.0);
    let row0 = mix(center, 0.5 * (west + east), t.x);
    let row1 = mix(0.5 * (north + south), 0.5 * diag, t.x);
    let along = mix(row0, row1, t.y);
    let edge = smoothstep(2.0, 3.0, strength / span);

    // Only suppress isolated impulses or an alternating checker. A matching
    // cardinal or one matching diagonal pair protects a one-pixel stroke.
    let card = abs(vec4f(n, s, w, e) - vec4f(m));
    let corners = abs(vec4f(a, b, c, d) - vec4f(m));
    let min_card = min(min(card.x, card.y), min(card.z, card.w));
    let min_diag = min(min(corners.x, corners.y), min(corners.z, corners.w));
    let max_diag = max(max(corners.x, corners.y), max(corners.z, corners.w));
    let isolated = smoothstep(0.65, 0.95, min_diag / span);
    let checker = 1.0 - smoothstep(0.05, 0.35, max_diag / span);
    let detail = smoothstep(0.65, 0.95, min_card / span) * max(isolated, checker);
    let mean = 0.25 * (north + south + west + east);
    let gate = params.aa * smoothstep(threshold, 2.0 * threshold, cross_span);
    // Half-pixel phase step coverage is 1/8 at 45 degrees, 1/4 at 2:1.
    // The tangent pair contributes 1/4 and 5/16 respectively before weighting.
    let slope = 2.0 * min(t.x, t.y);
    let weight = mix(0.8, 0.5, smoothstep(0.5, 1.0, slope));
    let smoothed = mix(center, along, weight * edge * gate);
    return mix(smoothed, mean, 0.14 * detail * gate);
}

// A bounded, luminance-only high frequency term for existing display-linear
// image detail. Suppress strong silhouette/high-contrast edges instead of
// amplifying ringing. Exposure and spatial AA have already been applied.
fn contrast_sharpen(p: vec2i, center: vec3f) -> vec3f {
    if params.sharpen <= 0.0 || params.gain <= 0.0 { return center; }
    let size = vec2i(textureDimensions(scene)) - 1;
    let y = dot(center, LUMA);
    if y <= 0.0001 { return center; }
    let n = dot(tap(p + vec2i(0,-1), size), LUMA);
    let s = dot(tap(p + vec2i(0, 1), size), LUMA);
    let w = dot(tap(p + vec2i(-1,0), size), LUMA);
    let e = dot(tap(p + vec2i( 1,0), size), LUMA);
    let lo = min(y, min(min(n,s), min(w,e)));
    let hi = max(y, max(max(n,s), max(w,e)));
    let span = hi - lo;
    let gate = 1.0 - smoothstep(0.10,0.45,span);
    let limit = min(0.04, span * 0.25);
    let detail = clamp(y - 0.25 * (n+s+w+e), -limit, limit);
    let target_luma = saturate(y + params.sharpen * gate * detail);
    // Scale rather than sharpen RGB channels individually to preserve hue.
    let peak = max(max(center.r,center.g),max(center.b,0.0001));
    let gain = clamp(target_luma / y, 0.0, 1.0 / peak);
    return center * gain;
}

@fragment
fn resolve(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    let p = vec2i(pos.xy);
    let source = textureLoad(scene, p, 0);
    var color = spatial_aa(p, display_rgb(source.rgb));
    color = contrast_sharpen(p, color);
    if params.encode_srgb > 0.0 {
        let hi = 1.055 * pow(color, vec3f(1.0 / 2.4)) - vec3f(0.055);
        color = select(hi, 12.92 * color, color <= vec3f(0.0031308));
    }
    return vec4f(color, source.a);
}
