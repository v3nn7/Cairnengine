// Both branches return linear display RGB. Only the final store applies sRGB.
struct Params {
    gain: f32,          // 0 = already mapped, otherwise 2^EV
    aa: f32,            // 0 = off, positive = tangent, negative = fast approximate
    encode_srgb: f32,   // 1 only on plain UNORM presentation targets
    sharpen: f32,     // original contrast-adaptive sharpening; 0 = off
}

@group(0) @binding(0) var scene: texture_2d<f32>;
@group(0) @binding(1) var<uniform> params: Params;

// Color grading in its own group: the exposure meter owns the Params layout.
struct Grade {
    balance: vec4f,   // white balance * color filter; w = 1 when any grading is active
    color: vec4f,     // contrast, saturation, hue rotation in radians, tone curve
    tone: vec4f,      // lift, 1/gamma, gain, film grain
    noise: vec4f,     // grain offset in x, vegetation coverage filter in y
}
@group(1) @binding(0) var<uniform> grade: Grade;
const LUMA = vec3f(0.2126, 0.7152, 0.0722);

@vertex
fn fullscreen(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    let xy = vec2f(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4f(xy * 2.0 - 1.0, 0.0, 1.0);
}

// Balance, contrast around mid-gray, saturation and hue of exposed scene-linear color.
fn grade_scene(rgb: vec3f) -> vec3f {
    var c = rgb * grade.balance.rgb;
    c = 0.18 * pow(max(c, vec3f(0.0)) / 0.18, vec3f(grade.color.x));
    c = max(mix(vec3f(dot(c, LUMA)), c, grade.color.y), vec3f(0.0));
    if grade.color.z != 0.0 {
        // Rodrigues rotation around the gray axis.
        let axis = vec3f(0.57735027);
        let co = cos(grade.color.z);
        let si = sin(grade.color.z);
        c = max(c * co + cross(axis, c) * si + axis * dot(axis, c) * (1.0 - co), vec3f(0.0));
    }
    return c;
}

// Same fits as the CPU reference in post_process.rs.
fn tone_curve(c: vec3f) -> vec3f {
    let curve = u32(grade.color.w + 0.5);
    if curve == 1u {
        return saturate((c * (2.51 * c + 0.03)) / (c * (2.43 * c + 0.59) + 0.14));
    }
    if curve == 2u {
        return c / (c + 1.0);
    }
    if curve == 3u {
        let inset = mat3x3f(
            vec3f(0.842479062, 0.042328242, 0.042375655),
            vec3f(0.0784336, 0.878468636, 0.0784336),
            vec3f(0.079223745, 0.079166127, 0.879142974));
        let outset = mat3x3f(
            vec3f(1.196879005, -0.052896852, -0.052971636),
            vec3f(-0.098020881, 1.15190313, -0.09804345),
            vec3f(-0.099029744, -0.098961177, 1.151073673));
        let x = saturate((log2(max(inset * c, vec3f(1e-10))) + 12.47393) / 16.5);
        let x2 = x * x;
        let x4 = x2 * x2;
        let fit = 15.5 * x4 * x2 - 40.14 * x4 * x + 31.96 * x4 - 6.868 * x2 * x
                + 0.4298 * x2 + 0.1191 * x - 0.00232;
        // The fit returns display-encoded values and this pass encodes on output.
        return pow(saturate(outset * fit), vec3f(2.2));
    }
    return saturate(c);
}

// Lift, gamma, gain and grain act on perceptual display values, once per pixel.
fn finish(p: vec2i, color: vec3f) -> vec3f {
    if params.gain == 0.0 || grade.balance.w == 0.0 {
        return color;
    }
    var v = sqrt(max(color, vec3f(0.0)));
    v = pow(max(v * grade.tone.z + grade.tone.x * (1.0 - v), vec3f(0.0)), vec3f(grade.tone.y));
    if grade.tone.w > 0.0 {
        var h = fract(vec3f(vec2f(p), grade.noise.x) * vec3f(0.1031, 0.1030, 0.0973));
        h += dot(h, h.yzx + 33.33);
        let noise = fract((h.x + h.y) * h.z) - 0.5;
        v += noise * grade.tone.w * 0.16 * (1.0 - 0.5 * dot(v, LUMA));
    }
    v = saturate(v);
    return v * v;
}

fn display_rgb(rgb: vec3f) -> vec3f {
    if params.gain == 0.0 {
        return saturate(rgb);
    }

    // Scale all three channels by F(Y)/Y. The toe meets black, F(0.18)
    // is close to Cairn's old fit, and the shoulder approaches 1 from below.
    var c = max(rgb, vec3f(0.0)) * params.gain;
    if grade.balance.w > 0.0 {
        c = grade_scene(c);
        if grade.color.w > 0.5 {
            return tone_curve(c);
        }
    }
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
    if grade.noise.y > 0.0 && params.gain > 0.0 {
        // A blade or isolated leaf can occupy only a fraction of a sample.
        // Estimate its coverage from the existing 3x3 neighbourhood. Reduce
        // the extra blend at continuous edges with a coherent Sobel normal.
        let ring=(2.0*(n+s+w+e)+a+b+c+d)/12.0;
        let impulse=smoothstep(0.06,0.42,abs(ring-m)/span);
        let coverage=gate*impulse*(1.0-edge);
        let neighborhood=(mean*8.0+nw+ne+sw+se)/12.0;
        return mix(smoothed,neighborhood,0.53*coverage);
    }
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
    color = finish(p, contrast_sharpen(p, color));
    if params.encode_srgb > 0.0 {
        let hi = 1.055 * pow(color, vec3f(1.0 / 2.4)) - vec3f(0.055);
        color = select(hi, 12.92 * color, color <= vec3f(0.0031308));
    }
    return vec4f(color, source.a);
}
