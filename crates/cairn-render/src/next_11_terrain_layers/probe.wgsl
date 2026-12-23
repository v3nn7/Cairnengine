// Test-only compatibility with the actual scene vertex interface, GGX and rock.
@fragment
fn check_terrain_scene(in: VertexOutput) -> @location(0) vec4<f32> {
    let p = in.world_pos;
    let s = terrain_surface(p, in.world_normal, dpdx(p), dpdy(p));
    let v = normalize(camera.camera_pos.xyz - p);
    let rock = NaturalParams(vec4<f32>(0.0, 0.0, 0.8, 1.0), vec4<f32>(0.0, 0.0, 0.0, 0.12));
    let dry = natural_surface(rock, s.albedo, s.roughness, s.geo, s.geo, v);
    let light = natural_direct(dry, v, normalize(-camera.sun_dir.xyz));
    return vec4<f32>(light * camera.sun_color.rgb, 1.0);
}

@vertex
fn probe_quad(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}

// 16 columns. Rows 0 and 2 store weights, rows 1 and 3 store RGB and roughness.
@fragment
fn probe_terrain(@builtin(position) pixel: vec4<f32>) -> @location(0) vec4<f32> {
    var p = vec3<f32>(0.25, 2.25, 0.25);
    var n = vec3<f32>(0.0, 1.0, 0.0);
    var dx = vec3<f32>(0.0);
    switch i32(pixel.x) {
        case 0: { p.y = 0.25; }
        case 2: { p.y = 6.25; }
        case 3: { p.y = 1.25; }
        case 4: { p.y = 5.25; }
        case 5: { n = vec3<f32>(sqrt(3.0), 1.0, 0.0); }
        case 6: { p = vec3<f32>(0.25, 6.25, 0.75); n = vec3<f32>(1.0, 0.0, 0.0); }
        case 7: { p = vec3<f32>(0.75, 2.75, 0.25); n = vec3<f32>(0.0, 0.0, -1.0); }
        case 8: { p.x = 0.75; n = -n; }
        case 9: { p = vec3<f32>(0.75, 6.25, 0.75); n = vec3<f32>(0.0); }
        case 10: { p = vec3<f32>(-0.25, -0.75, -0.75); n = vec3<f32>(1.0, 0.0, 0.0); }
        case 11: { p.x = 0.75; n = vec3<f32>(1.0, 0.0, 1.0); }
        case 12: { p = vec3<f32>(0.5, 2.25, 0.5); }
        case 13: { p = vec3<f32>(1.25, 2.25, -0.75); }
        case 14: { p = vec3<f32>(-0.75, 2.25, 1.25); }
        case 15: { n = -n; dx.x = 1.0; }
        default: {}
    }
    let s = terrain_surface(p, n, dx, vec3<f32>(0.0));
    return select(s.weights, vec4<f32>(s.albedo, s.roughness), u32(pixel.y) % 2u == 1u);
}
