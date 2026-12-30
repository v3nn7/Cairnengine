// Keep water geometry and impact coordinates identical in the surface
// shader and in the woodland particle pass.
struct Wave {
    phase: vec4<f32>,
    amplitude: vec4<f32>,
}

struct Water {
    patch_xz: vec4<f32>,
    geometry: vec4<f32>,
    optics: vec4<f32>,
    extinction_shore: vec4<f32>,
    scatter_foam: vec4<f32>,
    crest_hdr: vec4<f32>,
    ripple_a: vec4<f32>,
    ripple_b: vec4<f32>,
    reflection_view_proj: mat4x4<f32>,
    waves: array<Wave, 8>,
}

fn rain_hash(p: vec2<f32>) -> f32 {
    var q = fract(vec3<f32>(p.xyx) * vec3<f32>(0.1031, 0.1030, 0.0973));
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}

// Change position only when this site's individual wave has expired.
fn rain_center(tile:vec2f,cycle:f32)->vec2f {
    let key=tile+vec2f(0.317,0.153)*(cycle%1024.0);
    let jitter=vec2f(rain_hash(key+3.1),rain_hash(key+71.4));
    return vec2f(0.5)+(jitter-0.5)*0.31;
}
fn rain_event(tile:vec2f,phase:f32,cycle:f32)->vec2f {
    let t=phase+rain_hash(tile);
    return vec2f(fract(t),cycle+floor(t));
}
const RAIN_SPACING=vec2f(1.92,2.88);
const RAIN_SHIFT=0.57;
