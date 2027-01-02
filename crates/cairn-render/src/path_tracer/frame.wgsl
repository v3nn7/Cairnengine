// Shared by the tracer and the display passes. Mirrors `Frame` in mod.rs.
struct Frame {
    view_proj: mat4x4f,
    inv_view_proj: mat4x4f,
    eye: vec4f,        // w: radians per pixel
    sun_dir: vec4f,    // from the sun, w: angular radius
    sun_color: vec4f,  // w: share of ground mist
    ambient: vec4f,
    sky: vec4f,
    size: vec4u,       // width, height, first row, end row
    run: vec4u,        // seed, bounces, lamps
}

// A camera ray through `pixel`, which may be fractional.
fn camera_ray(frame: Frame, pixel: vec2f) -> array<vec3f, 2> {
    let ndc = vec2f(2.0, -2.0) * pixel / vec2f(frame.size.xy) + vec2f(-1.0, 1.0);
    let p = frame.inv_view_proj * vec4f(ndc, 0.0, 1.0);
    let q = frame.inv_view_proj * vec4f(ndc, 1.0, 1.0);
    return array(p.xyz / p.w, normalize(q.xyz * p.w - p.xyz * q.w));
}

fn oct_decode(bits: u32) -> vec3f {
    let p = unpack2x16snorm(bits);
    var n = vec3f(p, 1.0 - abs(p.x) - abs(p.y));
    let t = max(-n.z, 0.0);
    n.x += select(t, -t, n.x >= 0.0);
    n.y += select(t, -t, n.y >= 0.0);
    return normalize(n);
}

fn oct_encode(n: vec3f) -> u32 {
    let p = n.xy / (abs(n.x) + abs(n.y) + abs(n.z));
    let folded = (1.0 - abs(p.yx)) * select(vec2f(-1.0), vec2f(1.0), p >= vec2f(0.0));
    return pack2x16snorm(select(folded, p, n.z >= 0.0));
}

// What the first hit of a pixel looks like, for the noise filter.
struct Guide {
    normal: u32,
    albedo_rg: u32,
    albedo_b: u32,
    distance: f32, // negative: sky
}

fn guide_albedo(g: Guide) -> vec3f {
    return vec3f(unpack2x16unorm(g.albedo_rg), unpack2x16unorm(g.albedo_b).x);
}
