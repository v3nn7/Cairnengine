// Flags arrive through an interpolated varying, so round before testing bits.
// Resource-free routing, appended once with experimental_materials/natural.wgsl.
// CPU instance_flags packs two exact integer bits into the existing pbr.w.
fn route_relief_enabled(flags: f32) -> bool {
    return (u32(flags + 0.5) & 1u) != 0u;
}

fn route_wet_rock(flags: f32, metallic: f32) -> bool {
    return (u32(flags + 0.5) & 2u) != 0u && metallic <= 0.0001;
}

fn route_wet_surface(albedo: vec3<f32>, roughness: f32, geo: vec3<f32>,
                     mapped: vec3<f32>, v: vec3<f32>) -> NaturalSurface {
    // Same physical controls as NaturalParams::rock(0.9, 0.72, 0.12).
    let params = NaturalParams(vec4<f32>(0.0, 0.9, 0.72, 1.0),
                               vec4<f32>(0.0, 0.0, 0.0, 0.12));
    return natural_surface(params, albedo, roughness, geo, mapped, v);
}

// Rain water on any mesh: standing beads, drops running down steep faces and
// puddles on level ground.
struct RainFilm { n: vec3<f32>, roughness: f32, cover: f32, grain: f32 };

fn route_wetness(flags: f32, rain: f32) -> f32 {
    if ((u32(flags + 0.5) & 4u) == 0u) { return 0.0; }
    // An authored wet surface keeps its water when the forest is dry.
    return select(0.8, clamp(0.45 + 0.7 * rain, 0.0, 1.0), rain > 0.0);
}
fn route_hash(p: vec2<f32>) -> vec3<f32> {
    var q = fract(vec3<f32>(p.xyx) * vec3<f32>(0.1031, 0.1030, 0.0973));
    q += dot(q, q.yzx + 33.33);
    return fract((q.xxy + q.yzz) * q.zyx);
}
fn route_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = p - i;
    let u = f * f * (3.0 - 2.0 * f);
    return mix(mix(route_hash(i).x, route_hash(i + vec2<f32>(1.0, 0.0)).x, u.x),
               mix(route_hash(i + vec2<f32>(0.0, 1.0)).x, route_hash(i + vec2<f32>(1.0, 1.0)).x, u.x), u.y);
}
// XY tilts the normal toward the outline of a drop, Z is its coverage.
// Unresolved drops on paint and glass stay until about two cells share a
// pixel, because their random glints are what rain on a car looks like.
fn route_beads(uv: vec2<f32>, amount: f32, footprint: f32) -> vec3<f32> {
    if (footprint > 1.7) { return vec3<f32>(0.0); }
    let cell = floor(uv);
    let h = route_hash(cell + 17.0);
    if (h.x > amount) { return vec3<f32>(0.0); }
    let r = 0.14 + 0.27 * h.y * h.y;
    let d = uv - cell - 0.5 - (vec2<f32>(h.z, fract(h.z * 31.7)) - 0.5) * (1.0 - 2.2 * r);
    let t = length(d) / r;
    let edge = 0.5 * footprint / r + 0.02;
    let cover = (1.0 - smoothstep(1.0 - edge, 1.0 + edge, t)) * (1.0 - smoothstep(0.9, 1.7, footprint));
    return vec3<f32>(d / r * min(1.0, t), cover);
}
fn route_rain_film(local: vec3<f32>, world: vec3<f32>, geo: vec3<f32>, mapped: vec3<f32>,
                   flags: f32, wetness: f32, time: f32, dry_roughness: f32) -> RainFilm {
    // Imported meshes carry their drops along. Scaled unit cubes use world space.
    let p = select(world, local, (u32(flags + 0.5) & 8u) != 0u);
    let px = dpdx(p);
    let py = dpdy(p);
    let plane = abs(cross(px, py));
    var uv = p.xy;
    var du = px.xy;
    var dv = py.xy;
    if (plane.y > max(plane.x, plane.z)) { uv = p.xz; du = px.xz; dv = py.xz; }
    else if (plane.x > plane.z) { uv = p.zy; du = px.zy; dv = py.zy; }
    let size = max(length(du), length(dv));
    let side = normalize(cross(select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(geo.y) > 0.9), geo));
    let up = cross(geo, side);
    let steep = 1.0 - smoothstep(0.35, 0.8, abs(geo.y));
    let level = smoothstep(0.93, 0.985, geo.y);
    // Porous ground soaks up drops. Only closed surfaces make them bead.
    let imported = (u32(flags + 0.5) & 8u) != 0u;
    let closed = select(0.0, 1.0, imported) * (1.0 - smoothstep(0.55, 0.72, dry_roughness));
    var drop = vec3<f32>(0.0);
    if (closed > 0.0) {
        drop = route_beads(uv * 43.0, 0.40 * wetness, size * 43.0);
        for (var i = 0; i < 2; i++) {
            let scale = select(88.0, 190.0, i == 1);
            let small = route_beads(uv * scale + 3.7, 0.62 * wetness, size * scale);
            drop = mix(drop, small, small.z * (1.0 - drop.z));
        }
        drop.z *= closed;
    }
    if (steep * closed > 0.0) {
        // Every lane releases its drops at its own pace, with a wet trail above.
        let lane = floor(uv.x * 27.0);
        let h = route_hash(vec2<f32>(lane, 5.0));
        let fall = time * (0.05 + 0.16 * h.x) + 0.05 * sin(time * (0.7 + h.y) + h.z * 6.0);
        let track = vec2<f32>(uv.x * 27.0 + 0.22 * sin(uv.y * 23.0 + h.z * 9.0), (uv.y + fall) * 4.0 + h.y * 7.0);
        let cell = vec2<f32>(lane, floor(track.y));
        let k = route_hash(cell);
        let q = vec2<f32>(fract(track.x) - 0.5, (fract(track.y) - 0.25) * 27.0 / 4.0);
        let head = length(q * vec2<f32>(1.0, 0.72)) / 0.21;
        let trail = (1.0 - smoothstep(0.05, 0.13, abs(q.x))) * step(0.0, q.y) * (1.0 - smoothstep(0.5, 4.6, q.y));
        let on = step(k.x, 0.42 * wetness) * steep * (1.0 - smoothstep(0.2, 0.6, size * 27.0));
        let c = on * max(1.0 - smoothstep(0.85, 1.05, head), 0.55 * trail);
        drop = mix(drop, vec3<f32>(q.x / 0.21, select(q.y / 0.3, 0.0, q.y > 0.3), 1.0), c);
    }
    // World-space puddles fill the low spots of level ground.
    let pool = level * (1.0 - closed) * smoothstep(0.45, 0.68, 0.62 * route_noise(world.xz * 0.55 + 11.0) + 0.38 * route_noise(world.xz * 2.1) + 0.16 * (wetness - 0.6));
    var ripple = vec2<f32>(0.0);
    let calm = 1.0 - smoothstep(0.004, 0.016, size);
    if (pool * calm > 0.0) {
        for (var i = 0; i < 2; i++) {
            let grid = world.xz * (3.1 + 1.7 * f32(i)) + 7.3 * f32(i);
            let c = floor(grid);
            let age = fract(time * 0.9 + route_hash(c).x);
            let center = c + 0.3 + 0.4 * route_hash(c + floor(time * 0.9 + route_hash(c).x)).yz;
            let d = grid - center;
            let r = length(d);
            let wave = sin((r - age * 0.5) * 42.0) * exp(-abs(r - age * 0.5) * 16.0) * (1.0 - age);
            ripple += d / max(r, 0.01) * wave;
        }
    }
    let beads = drop.z * (1.0 - pool);
    var n = mix(mapped, geo, 0.55 * wetness * (1.0 - beads) * step(0.5, 1.0 - level));
    n = normalize(mix(n, geo + side * ripple.x * 0.07 * calm + up * ripple.y * 0.07 * calm, pool));
    n = normalize(n + (side * drop.x + up * drop.y) * (0.85 * beads));
    // Drops too small to resolve still widen the highlight.
    let hidden = smoothstep(0.25, 0.9, size * 62.0) * closed + (1.0 - closed);
    let cover = clamp(max(0.55 * wetness, max(beads, pool)), 0.0, 1.0);
    let roughness = mix(mix(0.16 + 0.15 * hidden + 0.16 * (1.0 - closed), 0.085, beads), 0.05, pool);
    // Stones and worn patches of asphalt and concrete below the water.
    let open_ground = level * (1.0 - closed);
    let coarse = route_noise(world.xz * 0.9 + 5.0) * 0.6 + route_noise(world.xz * 4.3) * 0.4;
    let stones = route_hash(floor(world.xz * 95.0)).x * (1.0 - smoothstep(0.004, 0.012, size));
    // Single stones blur with distance. Clusters of them still give the surface its texture there.
    let seen = sqrt(length(du) * length(dv));
    let near = 1.0 - smoothstep(0.009, 0.026, seen);
    let mid = 1.0 - smoothstep(0.02, 0.07, seen);
    var clusters = 0.0;
    var relief = vec2<f32>(0.0);
    if (open_ground * mid > 0.0) {
        let q = world.xz * 38.0;
        let here = route_noise(q);
        relief = vec2<f32>(route_noise(q + vec2<f32>(0.5, 0.0)), route_noise(q + vec2<f32>(0.0, 0.5))) - here;
        clusters = (here - 0.5) * 0.9 * near + (route_noise(world.xz * 13.0 + 2.0) - 0.5) * 0.75 * mid;
        relief *= 0.55 * near * open_ground * (1.0 - pool);
    }
    let grain = mix(1.0, (0.55 + 0.75 * coarse) * (0.86 + 0.5 * stones * stones) * (1.0 + clusters), open_ground);
    let bump = (route_hash(floor(world.xz * 95.0)).yz - 0.5) * (0.34 * open_ground * (1.0 - pool) * (1.0 - smoothstep(0.003, 0.010, size)));
    n = normalize(n + side * (bump.x + relief.x) + up * (bump.y + relief.y));
    return RainFilm(n, mix(roughness, roughness + 0.22 * (1.0 - coarse) - 0.16 * clusters, open_ground * (1.0 - pool)), cover, grain);
}
