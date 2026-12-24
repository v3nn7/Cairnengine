// Native sun flare. Visibility is evaluated once per view on a one-pixel
// attachment; the optical pass adds scene-linear radiance instead of tinting
// the whole view. No history; depth and radiance come from the current view.
struct Params {
    // Stable UV, aspect, intensity including authored light and edge fade.
    screen: vec4f,
    // Jittered depth UV, source sampling radius in pixels, high quality flag.
    source: vec4f,
    // Authored sunlight normalized to unit peak, retained as a fallback tint.
    color: vec4f,
}

@group(0) @binding(0) var<uniform> p: Params;
@group(0) @binding(1) var depth: texture_depth_2d;
@group(0) @binding(2) var hdr: texture_2d<f32>;
@group(0) @binding(3) var visibility: texture_2d<f32>;

struct ScreenVertex {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
}
@vertex
fn fullscreen(@builtin(vertex_index) i: u32) -> ScreenVertex {
    let v = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    return ScreenVertex(vec4f(v * 2.0 - 1.0, 0.0, 1.0), vec2f(v.x, 1.0 - v.y));
}

const LUMA: vec3f = vec3f(0.2126, 0.7152, 0.0722);
const DISK: array<vec2f, 13> = array<vec2f, 13>(
    vec2f(0.0), vec2f(0.7,0.0), vec2f(-0.7,0.0), vec2f(0.0,0.7), vec2f(0.0,-0.7),
    vec2f(0.50,0.50), vec2f(-0.50,0.50), vec2f(0.50,-0.50), vec2f(-0.50,-0.50),
    vec2f(0.95,0.0), vec2f(-0.95,0.0), vec2f(0.0,0.95), vec2f(0.0,-0.95),
);

@fragment
fn measure() -> @location(0) vec4f {
    let size = vec2f(textureDimensions(depth));
    let limit = vec2i(size) - 1;
    let count = select(5u, 13u, p.source.w > 0.5);
    var total = 0.0;
    var tint = vec3f(0.0);
    for (var i = 0u; i < count; i++) {
        let offset = DISK[i] * p.source.z;
        let a = p.source.xy * size + offset;
        let b = p.screen.xy * size + offset;
        // Outside-viewport samples count as blocked. Only untouched sky depth
        // is exposed to the directional source, never foreground geometry.
        if all(a >= vec2f(0.0)) && all(a < size) && all(b >= vec2f(0.0)) && all(b < size) {
            let z = textureLoad(depth, clamp(vec2i(a), vec2i(0), limit), 0);
            if z >= 0.9999999 {
                let radiance = clamp(textureLoad(hdr, clamp(vec2i(b), vec2i(0), limit), 0).rgb,
                                     vec3f(0.0), vec3f(64.0));
                // Using pre-bloom HDR suppresses the flare when the visible
                // sun disk is darkened by clouds/atmosphere. It is not a
                // substitute for a physical transmittance or transparent-depth buffer.
                let y = dot(radiance, LUMA);
                let bright = smoothstep(1.0, 5.0, y);
                let peak = max(max(radiance.r, radiance.g), max(radiance.b, 0.001));
                tint += mix(p.color.rgb, radiance / peak, 0.8) * bright;
                total += bright;
            }
        }
    }
    return vec4f(tint / f32(count), total / f32(count));
}

struct FlareVertex {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
    @location(1) @interpolate(flat) source_radiance: vec4f,
}
@vertex
fn optical_vertex(@builtin(vertex_index) i: u32) -> FlareVertex {
    let v = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    return FlareVertex(vec4f(v * 2.0 - 1.0, 0.0, 1.0), vec2f(v.x, 1.0-v.y), textureLoad(visibility, vec2i(0), 0));
}
fn gaussian(r: f32, radius: f32) -> f32 {
    let x = r / max(radius, 0.0001);
    return exp(-x * x);
}
fn ring(r: f32, radius: f32, width: f32) -> f32 {
    return gaussian(abs(r - radius), width);
}
@fragment
fn optical(v: FlareVertex) -> @location(0) vec4f {
    if v.source_radiance.a <= 0.0001 {
        return vec4f(0.0);
    }
    let metric = vec2f(p.screen.z, 1.0);
    let pos = (v.uv - vec2f(0.5)) * metric;
    let sun = (p.screen.xy - vec2f(0.5)) * metric;
    let core = length(pos - sun);
    // Warm halo, faint veiling glare, two subtle internal reflections along
    // the optical axis. Keep the ghost energy zero near axis alignment.
    let ghost_gain = smoothstep(0.04, 0.22, length(sun));
    var flare = vec3f(0.25, 0.22, 0.19) * gaussian(core, 0.055);
    flare += vec3f(0.05, 0.047, 0.042) * gaussian(core, 0.22);
    let a = length(pos + sun * 0.42);
    flare += ghost_gain * vec3f(0.09, 0.14, 0.10)
             * (0.25 * gaussian(a, 0.043) + ring(a, 0.038, 0.008));
    let b = length(pos + sun * 0.9);
    flare += ghost_gain * vec3f(0.13, 0.085, 0.055) * gaussian(b, 0.022);
    if p.source.w > 0.5 {
        let c = length(pos - sun * 0.3);
        flare += ghost_gain * vec3f(0.046, 0.058, 0.09) * ring(c, 0.083, 0.009);
    }
    return vec4f(max(flare * v.source_radiance.rgb * p.screen.w, vec3f(0.0)), 0.0);
}
