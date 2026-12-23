// Standalone preview receivers in world XY. Lighting uses direct_ggx from
// the production forward source. The visible stamps all come from the batch.
fn fixture_hash(p: vec2f) -> f32 {
    var p3 = fract(p.xyx * vec3f(0.1031, 0.1030, 0.0973));
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

fn fixture_noise(p: vec2f) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let k = f * f * (3.0 - 2.0 * f);
    return mix(mix(fixture_hash(i), fixture_hash(i + vec2f(1.0, 0.0)), k.x),
               mix(fixture_hash(i + vec2f(0.0, 1.0)), fixture_hash(i + 1.0), k.x), k.y);
}

fn fixture_panel(p: vec2f) -> f32 {
    let edge = abs(p) - vec2f(0.90, 1.75);
    return min(max(edge.x, edge.y), 0.0) + length(max(edge, vec2f(0.0))) - 0.09;
}

fn fixture_sample(frag: vec2f) -> vec3f {
    let uv = frag.xy / vec2f(1280.0, 800.0);
    let screen = uv - 0.5;
    let xy = vec2f(screen.x * 6.94, screen.y * 4.55) / (1.0 + screen.y * 0.245);
    let column = clamp(round(xy.x / 2.08), -1.0, 1.0);
    let local = xy - vec2f(column * 2.08, 0.0);
    let sdf = fixture_panel(local);
    let grain = fixture_noise(xy * 142.0);
    let grit = fixture_noise(xy * 60.0);
    let mottling = 0.48 * fixture_noise(xy * 5.3) + 0.32 * fixture_noise(xy * 13.4)
                  + 0.20 * fixture_noise(xy * 47.0);
    let pore = smoothstep(0.72, 0.91, grit * 0.66 + 0.34 * grain);
    let streaks = fixture_noise(xy * vec2f(9.0, 204.0));
    let fastener = abs(local) - vec2f(0.817, 1.666);
    let radius = length(fastener);
    let ring = 1.0 - smoothstep(0.069, 0.073, radius);
    let screw = 1.0 - smoothstep(0.048, 0.054, radius);
    let slot = (1.0 - smoothstep(0.005, 0.009, abs(dot(fastener, vec2f(0.81, 0.58)))))
             * (1.0 - smoothstep(0.032, 0.041, radius));
    let bevel = smoothstep(-0.037, -0.002, sdf);
    let scratches = select(0.0, streaks - 0.5, column > 0.5);
    let height = -0.044 * bevel + 0.014 * screw - 0.008 * ring - 0.008 * slot
               - 0.005 * pore + 0.002 * grain + 0.002 * scratches + 0.004 * mottling;
    let world = vec3f(xy, height);
    let dx = dpdx(world);
    let dy = dpdy(world);
    let n = normalize(cross(dx, dy));
    let coverage = 1.0 - smoothstep(-0.003, 0.003, sdf);
    let drop = fixture_panel(local - vec2f(0.052, 0.072));
    let shadow = smoothstep(-0.05, 0.10, drop) * smoothstep(-0.015, 0.09, sdf);
    let ground = vec3f(0.030, 0.041, 0.055) * (0.62 + 0.55 * grain) * (0.16 + 0.84 * shadow);

    var color = vec3f(0.285, 0.32, 0.34);
    var orm = vec3f(0.90, 0.75, 0.02);
    if column == 0.0 {
        color = vec3f(0.47, 0.39, 0.28);
        orm = vec3f(0.94, 0.74, 0.0);
    }
    if column > 0.5 {
        color = vec3f(0.022, 0.133, 0.161);
        orm = vec3f(0.98, 0.44, 0.24);
    }
    color *= 0.44 + 0.58 * mottling + 0.27 * grit + 0.25 * grain - 0.32 * pore;
    color = mix(color, vec3f(0.011), ring);
    color = mix(color, vec3f(0.34, 0.35, 0.34) * (1.0 - 0.94 * slot), screw);
    orm = mix(orm, vec3f(0.74, 0.30, 0.91), screw);
    let material = pbr_decals_apply(world, vec3f(0.0, 0.0, 1.0), dx, dy,
                                   DecalSurface(color, n, orm));
    let v = normalize(vec3f(0.0, 3.5, 7.0) - world);
    let N = material.normal;
    let r = material.orm.g;
    let m = material.orm.b;
    let c = material.albedo;
    let key = normalize(vec3f(-2.9, -3.9, 5.0) - world);
    let fill = normalize(vec3f(4.0, -2.6, 1.8) - world);
    let reflected = reflect(-v, N);
    let stripe = 1.0 - smoothstep(0.09, 0.16 + r * 0.42, abs(reflected.y + 0.42));
    let env = vec3f(0.16, 0.23, 0.28) + vec3f(1.9, 2.1, 2.3) * stripe * (1.0 - r);
    let ambient = c * (1.0 - m) * vec3f(0.20, 0.23, 0.25) + mix(vec3f(0.04), c, m) * env;
    let lit = material.orm.r * ambient
            + vec3f(3.00, 2.68, 2.38) * direct_ggx(N, v, key, c, m, r)
            + vec3f(0.42, 0.62, 0.92) * direct_ggx(N, v, fill, c, m, r);
    let radiance = mix(ground, lit, coverage) * (1.06 - 0.64 * dot(screen, screen));
    return radiance;
}

@fragment fn decal_preview(@builtin(position) frag: vec4f) -> @location(0) vec4f {
    // Four subpixel positions. Average linear radiance before the display curve.
    var light = vec3f(0.0);
    for (var i = 0u; i < 4u; i++) {
        let offset = vec2f(f32(i & 1u), f32(i >> 1u)) * 0.5 - 0.25;
        light += 0.25 * fixture_sample(frag.xy + offset);
    }
    return vec4f(light / (1.0 + light * 0.73), 1.0);
}
