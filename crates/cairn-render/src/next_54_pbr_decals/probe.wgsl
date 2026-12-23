// Material readback only. Each 16 x 3 strip uses one batch.
@vertex fn decal_triangle(@builtin(vertex_index) id: u32) -> @builtin(position) vec4f {
    let p = array<vec2f, 3>(vec2f(-1.0, -1.0), vec2f(3.0, -1.0), vec2f(-1.0, 3.0));
    return vec4f(p[id], 0.0, 1.0);
}

@fragment fn decal_probe(@builtin(position) pixel: vec4f) -> @location(0) vec4f {
    var world = vec3f(0.0);
    var geo = vec3f(0.0, 0.0, 1.0);
    var n = geo;
    switch u32(pixel.x) {
        case 1u: { world.x = 1.01; }
        case 2u: { world.z = 0.26; }
        case 3u: { world.x = 0.9; }
        case 4u: { world.y = -0.9; }
        case 5u: { geo = -geo; n = geo; }
        case 6u: { geo = vec3f(0.8660254, 0.0, 0.5); n = geo; }
        case 7u: { n = vec3f(0.0, 0.6, 0.8); }
        case 8u: { world.x = -0.999; }
        case 9u: { world.z = -0.225; }
        case 10u: { world.z = 0.25; }
        case 11u: { world.x = 1.0; }
        case 12u: { world.z = -0.26; }
        case 13u: { geo = vec3f(0.0, 1.0, 0.0); n = geo; }
        case 14u: { world = vec3f(0.9, 0.9, 0.0); }
        case 15u: { world.y = 1.01; }
        default: {}
    }
    let grad = select(2.0, 0.0, u32(pixel.x) == 3u);
    let s = pbr_decals_apply(world, geo, vec3f(grad, 0.0, 0.0), vec3f(0.0, grad, 0.0),
        DecalSurface(vec3f(0.2, 0.3, 0.4), n, vec3f(0.8, 0.8, 0.0)));
    switch u32(pixel.y) % 3u {
        case 0u: { return vec4f(s.albedo, 1.0); }
        case 1u: { return vec4f(s.normal, 1.0); }
        default: { return vec4f(s.orm, 1.0); }
    }
}
