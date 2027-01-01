// Leaves and petals on closed-form paths. Appended to the forward shader, which
// supplies the camera, lamps and their ground bounce.
struct LeafBox {
    center: vec4f,   // floor center, wind strength
    size: vec4f,     // width, fall height, depth, piece length
    color_a: vec4f,  // w: 1 for petals
    color_b: vec4f,  // w: lowest height in the map
    motion: vec4f,   // fall speed, share on the ground
}
@group(2) @binding(0) var<uniform> leaf_box: LeafBox;
@group(2) @binding(1) var leaf_ground: texture_2d<f32>;

struct LeafOut {
    @builtin(position) clip: vec4f,
    @location(0) p: vec3f,
    @location(1) n: vec3f,
    @location(2) uv: vec2f,
    @location(3) @interpolate(flat) seed: vec2f,
}
fn leaf_hash(a: u32, b: u32) -> vec4f {
    var v = vec4u(a, b, a ^ 0x9e3779b9u, b + 0x85ebca6bu) * 1664525u + 1013904223u;
    v.x += v.y * v.w; v.y += v.z * v.x; v.z += v.x * v.y; v.w += v.y * v.z;
    v ^= v >> vec4u(16u);
    v.x += v.y * v.w; v.y += v.z * v.x; v.z += v.x * v.y; v.w += v.y * v.z;
    return vec4f(v >> vec4u(8u)) / 16777216.0;
}
fn leaf_floor(xz: vec2f) -> f32 {
    let side = vec2f(textureDimensions(leaf_ground));
    let g = clamp(((xz - leaf_box.center.xz) / leaf_box.size.xz + 0.5) * side - 0.5, vec2f(0.0), side - 1.001);
    let i = vec2i(g);
    let f = fract(g);
    let h = vec4f(textureLoad(leaf_ground, i, 0).r, textureLoad(leaf_ground, i + vec2i(1, 0), 0).r,
                  textureLoad(leaf_ground, i + vec2i(0, 1), 0).r, textureLoad(leaf_ground, i + vec2i(1, 1), 0).r);
    // Never average across the side of an object. A piece lies on one of its levels.
    if max(max(h.x, h.y), max(h.z, h.w)) - min(min(h.x, h.y), min(h.z, h.w)) > 0.12 {
        return select(select(h.x, h.y, f.x > 0.5), select(h.z, h.w, f.x > 0.5), f.y > 0.5);
    }
    return mix(mix(h.x, h.y, f.x), mix(h.z, h.w, f.x), f.y);
}
// Gusts travel over the box along the wind.
fn leaf_gust(xz: vec2f, time: f32) -> f32 {
    let s = dot(xz, vec2f(0.935, 0.355));
    let wave = sin(time * 0.9 - s * 0.34) * sin(time * 0.37 - s * 0.11 + 1.7);
    return smoothstep(0.05, 0.85, wave);
}
fn leaf_turn(v: vec3f, axis: vec3f, angle: f32) -> vec3f {
    let c = cos(angle);
    return v * c + cross(axis, v) * sin(angle) + axis * dot(axis, v) * (1.0 - c);
}
@vertex fn leaf_vs(@builtin(vertex_index) vertex: u32, @builtin(instance_index) index: u32) -> LeafOut {
    let time = camera.weather.x;
    let fixed = leaf_hash(index, 77u);
    let speed = leaf_box.motion.x * (0.72 + 0.56 * fixed.x);
    let fall = leaf_box.size.y / speed;
    let rest = fall * leaf_box.motion.y / (1.0 - leaf_box.motion.y);
    let clock = time / (fall + rest) + fixed.y * 64.0;
    let life = leaf_hash(index, u32(clock) + 1000u);
    let age = fract(clock) * (fall + rest);
    let wind = leaf_box.center.w;
    let heading = vec2f(0.935, 0.355);
    var xz = leaf_box.center.xz + (life.xy - 0.5) * leaf_box.size.xz;
    var y: f32;
    var tumble = 0.0;
    if age < fall {
        // Count down to the landing point, so a path always ends on the ground.
        let left = fall - age;
        let calm = smoothstep(0.0, 0.8, left);
        let phase = time * (1.9 + 1.6 * fixed.z) + fixed.w * 40.0;
        y = leaf_floor(xz) + speed * left + 0.10 * calm * sin(phase * 2.0);
        xz -= heading * (wind * (0.75 + 0.5 * fixed.z) * left);
        xz += calm * (0.34 * vec2f(sin(phase), cos(phase * 0.83 + 1.0))
            + heading * (wind * 1.1 * (leaf_gust(xz, time) - 0.3)));
        tumble = calm;
    } else {
        // Gusts push settled pieces along. The slide only ever grows.
        let lying = age - fall;
        let light = fixed.z * fixed.z;
        let slide = wind * 0.20 * light * (lying + 0.9 * sin(lying * 0.7 + fixed.w * 6.0) - 0.9 * sin(fixed.w * 6.0));
        xz += heading * slide + vec2f(-0.355, 0.935) * (0.25 * slide * sin(lying * 0.31 + fixed.w * 9.0));
        let gust = leaf_gust(xz, time) * wind * light;
        y = leaf_floor(xz) + 0.03 * gust * (1.0 + sin(time * 9.0 + fixed.w * 50.0));
        tumble = 0.25 * min(1.0, gust);
    }
    let edge = smoothstep(0.0, 0.6, age) * (1.0 - smoothstep(rest - 0.7, rest, age - fall));
    let length_m = leaf_box.size.w * (0.65 + 0.7 * life.w) * edge;
    // Two halves folded along the midrib, three rows long.
    let corner = array<vec2u, 6>(vec2u(0, 0), vec2u(1, 0), vec2u(0, 1), vec2u(0, 1), vec2u(1, 0), vec2u(1, 1))[vertex % 6u];
    let quad = vertex / 6u;
    let u = f32(quad % 2u + corner.x) - 1.0;
    let v = f32(quad / 2u + corner.y) / 2.0;
    let fold = 0.16 + 0.22 * life.z;
    let curl = 0.30 * (fixed.x - 0.3);
    var q = vec3f(u * 0.5 * (1.0 - 0.4 * fold), abs(u) * 0.5 * fold + curl * (v - 0.5) * (v - 0.5), v - 0.5);
    var n = normalize(vec3f(-sign(u) * fold, 1.0, -2.0 * curl * (v - 0.5)));
    let spin = life.z * 6.2831853 + tumble * time * (1.1 + fixed.x);
    let axis = normalize(vec3f(cos(fixed.w * 6.3), 0.25, sin(fixed.w * 6.3)));
    let roll = tumble * (time * (2.3 + 2.0 * fixed.y) + fixed.z * 20.0);
    q = leaf_turn(leaf_turn(q, axis, roll), vec3f(0, 1, 0), spin);
    n = leaf_turn(leaf_turn(n, axis, roll), vec3f(0, 1, 0), spin);
    var out: LeafOut;
    out.p = vec3f(xz.x, y + 0.008, xz.y) + q * length_m;
    out.clip = camera.view_proj * vec4f(out.p, 1.0);
    if edge <= 0.0 || index >= u32(leaf_box.motion.z) { out.clip = vec4f(0, 0, -1, 1); }
    out.n = n;
    out.uv = vec2f(u, v);
    out.seed = life.zw;
    return out;
}
@fragment fn leaf_fs(in: LeafOut) -> @location(0) vec4f {
    let petal = leaf_box.color_a.w > 0.5;
    let x = abs(in.uv.x);
    let v = in.uv.y;
    // Half width of the outline at this position along the midrib.
    var w = 0.80 * pow(max(0.0, sin(3.14159 * pow(v, 0.78))), 0.85) * (1.0 + 0.10 * sin(v * 46.0));
    if petal { w = 0.92 * sqrt(max(0.0, sin(3.14159 * pow(v, 0.62)))) * (1.0 - 0.5 * smoothstep(0.86, 1.0, v) * (1.0 - smoothstep(0.0, 0.3, x))); }
    if x > w { discard; }
    let view = normalize(camera.camera_pos.xyz - in.p);
    var n = normalize(in.n);
    if dot(n, view) < 0.0 { n = -n; }
    let rib = 1.0 - smoothstep(0.02, 0.07, x);
    let vein = 1.0 - smoothstep(0.0, 0.16, abs(fract(v * 7.0 - x * 0.9) - 0.5));
    var albedo = mix(leaf_box.color_a.rgb, leaf_box.color_b.rgb, in.seed.x) * (0.66 + 0.5 * in.seed.y);
    albedo *= select(1.0 + 0.45 * rib + 0.16 * vein - 0.35 * smoothstep(0.6, 1.0, x / max(w, 0.01)), 0.85 + 0.3 * v, petal);
    let sheet = albedo * vec3f(1.1, 0.85, 0.5);
    let wet = camera.weather.z;
    var light = vec3f(0.0);
    var spec = vec3f(0.0);
    let sun = normalize(-camera.sun_dir.xyz);
    let sun_cos = dot(n, sun);
    light += camera.sun_color.rgb * (albedo * max(sun_cos, 0.0) + 0.6 * sheet * max(-sun_cos, 0.0)) * 0.6;
    for (var i = 0; i < min(i32(camera.debug_flags.y + 0.5), 4); i++) {
        let power = lamp_power(i, in.p);
        if all(power <= vec3f(0.0)) { continue; }
        let dir = power_dir(i, in.p);
        let c = dot(n, dir);
        light += power * (albedo * max(c, 0.0) + 0.6 * sheet * max(-c, 0.0)) / 3.14159;
        let h = max(dot(n, normalize(dir + view)), 0.0);
        spec += power * (0.02 + 0.10 * wet) * pow(h, 42.0) * step(0.0, c);
    }
    let ambient = camera.ambient_color.rgb + camera.sky_color.rgb * 0.25 * (0.6 + 0.4 * n.y);
    light += albedo * (ambient + lamp_bounce(in.p, n) + 0.5 * lamp_bounce(in.p, -n));
    return vec4f(cairn_aerial_perspective(light + spec, in.p, 0.0), 1.0);
}
