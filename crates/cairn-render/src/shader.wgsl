struct CameraUniform {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    light_view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    sun_dir: vec4<f32>,
    sun_color: vec4<f32>,
    ambient_color: vec4<f32>,
    sky_color: vec4<f32>,
    debug_flags: vec4<f32>,
    point_light_pos: array<vec4<f32>, 4>,
    point_light_color: array<vec4<f32>, 4>,
    refl_box_inv: array<mat4x4<f32>, 16>,
    refl_box_color: array<vec4<f32>, 16>,
};

@group(0) @binding(0)
var<uniform> camera: CameraUniform;

@group(1) @binding(0)
var shadow_map: texture_depth_2d;
@group(1) @binding(1)
var shadow_sampler: sampler_comparison;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
};

struct InstanceInput {
    @location(2) model_0: vec4<f32>,
    @location(3) model_1: vec4<f32>,
    @location(4) model_2: vec4<f32>,
    @location(5) model_3: vec4<f32>,
    @location(6) color: vec4<f32>,
    @location(7) pbr: vec4<f32>,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) local_pos: vec3<f32>,
    @location(3) color: vec3<f32>,
    @location(4) light_clip_pos: vec4<f32>,
    @location(5) pbr: vec4<f32>,
};

@vertex
fn vs_shadow(vert: VertexInput, inst: InstanceInput) -> @builtin(position) vec4<f32> {
    let model = mat4x4<f32>(
        inst.model_0,
        inst.model_1,
        inst.model_2,
        inst.model_3,
    );
    return camera.light_view_proj * model * vec4<f32>(vert.position, 1.0);
}

@vertex
fn vs_main(vert: VertexInput, inst: InstanceInput) -> VertexOutput {
    let model = mat4x4<f32>(
        inst.model_0,
        inst.model_1,
        inst.model_2,
        inst.model_3,
    );

    let world_pos4 = model * vec4<f32>(vert.position, 1.0);
    let world_normal = normalize((model * vec4<f32>(vert.normal, 0.0)).xyz);

    var out: VertexOutput;
    out.clip_position = camera.view_proj * world_pos4;
    out.world_pos = world_pos4.xyz;
    out.world_normal = world_normal;
    out.local_pos = vert.position;
    out.color = inst.color.rgb;
    out.light_clip_pos = camera.light_view_proj * world_pos4;
    out.pbr = inst.pbr;
    return out;
}

fn sample_shadow_pcf(light_clip_pos: vec4<f32>, ndotl: f32) -> f32 {
    let proj = light_clip_pos.xyz / max(light_clip_pos.w, 0.0001);
    let uv = vec2<f32>(proj.x * 0.5 + 0.5, 0.5 - proj.y * 0.5);
    if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0 || proj.z < 0.0 || proj.z > 1.0) {
        return 1.0;
    }

    let bias = max(0.0018 * (1.0 - ndotl), 0.00045);
    let texel = 1.0 / 2048.0;
    var sum = 0.0;
    for (var y = -1; y <= 1; y = y + 1) {
        for (var x = -1; x <= 1; x = x + 1) {
            let offset = vec2<f32>(f32(x), f32(y)) * texel;
            sum += textureSampleCompare(shadow_map, shadow_sampler, uv + offset, proj.z - bias);
        }
    }
    return sum / 9.0;
}

fn intersect_unit_box(ro_l: vec3<f32>, rd_l: vec3<f32>) -> vec2<f32> {
    let inv_d = 1.0 / rd_l;
    let t0 = (-vec3<f32>(0.5) - ro_l) * inv_d;
    let t1 = (vec3<f32>(0.5) - ro_l) * inv_d;
    let tmin_v = min(t0, t1);
    let tmax_v = max(t0, t1);
    let tmin = max(max(tmin_v.x, tmin_v.y), tmin_v.z);
    let tmax = min(min(tmax_v.x, tmax_v.y), tmax_v.z);
    return vec2<f32>(tmin, tmax);
}

fn eval_sky_env(
    rd: vec3<f32>,
    sun_l: vec3<f32>,
    horizon_col: vec3<f32>,
    zenith_col: vec3<f32>,
    ground_bounce: vec3<f32>,
    roughness: f32,
) -> vec3<f32> {
    let sky_t = pow(clamp(rd.y * 1.6, 0.0, 1.0), 0.58);
    let deep_zenith = vec3<f32>(0.05, 0.14, 0.34);
    let upper_env = mix(horizon_col * 1.12, deep_zenith, sky_t);
    // Crisp high-contrast studio/sky reflection wisps so mirror faces feel genuinely glossy
    let cloud_u = rd.x / max(rd.y + 0.16, 0.16);
    let cloud_v = rd.z / max(rd.y + 0.16, 0.16);
    let cloud_w = sin(cloud_u * 1.6 + cloud_v * 0.9) * cos(cloud_v * 1.4 - cloud_u * 0.6);
    let clouds = smoothstep(0.18, 0.78, cloud_w) * smoothstep(0.05, 0.30, rd.y) * (1.0 - roughness * 0.88);
    let refl_sun_cos = max(dot(rd, sun_l), 0.0);
    let sun_disc = smoothstep(0.9982, 0.9994, refl_sun_cos) * mix(14.0, 1.0, roughness);
    let sun_sharp = pow(refl_sun_cos, mix(720.0, 16.0, roughness)) * mix(6.0, 0.4, roughness);
    let sun_halo = pow(refl_sun_cos, mix(42.0, 4.0, roughness)) * 0.55;
    let env_sharp = select(
        mix(horizon_col * 1.12, ground_bounce, clamp(-rd.y * 2.4, 0.0, 1.0)),
        upper_env + vec3<f32>(0.34, 0.38, 0.44) * clouds,
        rd.y >= 0.0,
    ) + camera.sun_color.rgb * (sun_disc + sun_sharp + sun_halo);
    let env_blur = mix(ground_bounce, (deep_zenith + horizon_col) * 0.5, 0.5 + 0.5 * rd.y);
    return mix(env_sharp, env_blur, roughness * roughness);
}

fn box_hit_normal(p_l: vec3<f32>, inv_m: mat4x4<f32>) -> vec3<f32> {
    let ap = abs(p_l);
    var n_l = vec3<f32>(0.0, 1.0, 0.0);
    if (ap.x >= ap.y && ap.x >= ap.z) {
        n_l = vec3<f32>(sign(p_l.x), 0.0, 0.0);
    } else if (ap.y >= ap.x && ap.y >= ap.z) {
        n_l = vec3<f32>(0.0, sign(p_l.y), 0.0);
    } else {
        n_l = vec3<f32>(0.0, 0.0, sign(p_l.z));
    }
    return normalize((transpose(inv_m) * vec4<f32>(n_l, 0.0)).xyz);
}

fn trace_box_shadow(ro: vec3<f32>, sun_l: vec3<f32>, skip_idx: i32) -> f32 {
    let box_count = i32(camera.debug_flags.z + 0.5);
    for (var i = 0; i < 16; i = i + 1) {
        if (i >= box_count) {
            break;
        }
        if (i == skip_idx) {
            continue;
        }
        let inv_m = camera.refl_box_inv[i];
        let ro_l = (inv_m * vec4<f32>(ro, 1.0)).xyz;
        let rd_l = (inv_m * vec4<f32>(sun_l, 0.0)).xyz;
        let tt = intersect_unit_box(ro_l, rd_l);
        if (tt.y > tt.x && tt.x > 0.02) {
            return 0.25;
        }
    }
    return 1.0;
}

fn eval_local_lights_simple(p: vec3<f32>, n: vec3<f32>, albedo: vec3<f32>) -> vec3<f32> {
    var acc = vec3<f32>(0.0);
    let pl_count = i32(camera.debug_flags.y + 0.5);
    for (var i = 0; i < 4; i = i + 1) {
        if (i >= pl_count) {
            break;
        }
        let pl_pos = camera.point_light_pos[i].xyz;
        let pl_range = max(camera.point_light_pos[i].w, 0.1);
        let to_l = pl_pos - p;
        let d = length(to_l);
        if (d < pl_range) {
            let pl_l = to_l / max(d, 0.0001);
            let ndl = max(dot(n, pl_l), 0.0);
            let atten = pow(clamp(1.0 - d / pl_range, 0.0, 1.0), 2.0) * camera.point_light_color[i].w;
            acc += albedo * camera.point_light_color[i].rgb * (ndl * atten);
        }
    }
    return acc;
}

fn trace_scene_reflection_single(
    ro: vec3<f32>,
    rd: vec3<f32>,
    sun_l: vec3<f32>,
    horizon_col: vec3<f32>,
    zenith_col: vec3<f32>,
    ground_bounce: vec3<f32>,
    sky_fill: vec3<f32>,
    skip_idx: i32,
) -> vec4<f32> {
    var best_t = 1e9;
    var best_idx = -1;
    var hit_p = ro;
    var hit_n = vec3<f32>(0.0, 1.0, 0.0);
    var hit_col = vec3<f32>(0.0);
    var hit = false;

    let box_count = i32(camera.debug_flags.z + 0.5);
    for (var i = 0; i < 16; i = i + 1) {
        if (i >= box_count) {
            break;
        }
        if (i == skip_idx) {
            continue;
        }
        let inv_m = camera.refl_box_inv[i];
        let ro_l = (inv_m * vec4<f32>(ro, 1.0)).xyz;
        let rd_l = (inv_m * vec4<f32>(rd, 0.0)).xyz;
        let hit_tt = intersect_unit_box(ro_l, rd_l);
        if (hit_tt.y > hit_tt.x && hit_tt.x > 0.005 && hit_tt.x < best_t) {
            let p_l = ro_l + rd_l * hit_tt.x;
            let n_cand = box_hit_normal(p_l, inv_m);
            if (dot(rd, n_cand) < 0.0) {
                best_t = hit_tt.x;
                best_idx = i;
                hit_p = ro + rd * hit_tt.x;
                hit_n = n_cand;
                hit = true;
            }
        }
    }

    if (hit && best_idx >= 0) {
        let albedo = camera.refl_box_color[best_idx].rgb;
        let box_rough = clamp(camera.refl_box_color[best_idx].a, 0.04, 1.0);
        let box_ndotl = max(dot(hit_n, sun_l), 0.0);
        let sh = trace_box_shadow(hit_p + hit_n * 0.015, sun_l, best_idx);
        let hv = normalize(sun_l - rd);
        let spec = pow(max(dot(hit_n, hv), 0.0), mix(128.0, 8.0, box_rough)) * (1.0 - box_rough) * 0.85 * sh;
        let hemi_b = 0.5 * hit_n.y + 0.5;
        let box_sky = mix(vec3<f32>(0.06, 0.075, 0.10), horizon_col + vec3<f32>(0.12, 0.16, 0.24), hemi_b);
        let base_lit = albedo * (camera.sun_color.rgb * box_ndotl * sh + camera.ambient_color.rgb + box_sky * 0.55)
            + eval_local_lights_simple(hit_p, hit_n, albedo)
            + camera.sun_color.rgb * spec;
        let env_2 = eval_sky_env(reflect(rd, hit_n), sun_l, horizon_col, zenith_col, ground_bounce, box_rough);
        let sheen = pow(1.0 - max(dot(hit_n, -rd), 0.0), 4.0) * (1.0 - box_rough) * 0.45;
        let dist_fog = clamp((best_t - 12.0) / 46.0, 0.0, 1.0);
        hit_col = mix(mix(base_lit, env_2, sheen), horizon_col, dist_fog * dist_fog);
        return vec4<f32>(hit_col, f32(best_idx) + 1.0);
    }

    // Intersect analytical ground plane (y = -0.05 to match default scene plane) with crisp AA grid matching fs_main
    if (rd.y < -0.001) {
        let tg = (-0.05 - ro.y) / rd.y;
        if (tg > 0.01 && tg < best_t) {
            let gp = ro + rd * tg;
            let dist_r = length(gp.xz);
            var gcol = vec3<f32>(0.42, 0.45, 0.50);
            let aa = clamp(tg * 0.006, 0.008, 0.055);
            let g_minor = abs(fract(gp.xz - 0.5) - 0.5);
            let g_major = abs(fract(gp.xz * 0.2 - 0.5) - 0.5);
            let minor_hit = smoothstep(aa, 0.0, min(g_minor.x, g_minor.y));
            let major_hit = smoothstep(aa * 0.75, 0.0, min(g_major.x, g_major.y));
            let radial = clamp(1.0 - dist_r / 20.0, 0.0, 1.0);
            gcol = mix(gcol, vec3<f32>(0.62, 0.66, 0.72), minor_hit * 0.26 * radial);
            gcol = mix(gcol, vec3<f32>(0.68, 0.60, 0.50), major_hit * 0.30 * radial);
            let ao_center = exp(-dot(gp.xz, gp.xz) * 0.32) * 0.45;
            let mono_d = gp.xz - vec2<f32>(-3.2, -2.0);
            let ao_mono = exp(-dot(mono_d, mono_d) * 0.85) * 0.38;
            gcol *= (1.0 - clamp(ao_center + ao_mono, 0.0, 0.6));
            let sh = trace_box_shadow(gp + vec3<f32>(0.0, 0.04, 0.0), sun_l, -1);
            let g_lit = gcol * (camera.sun_color.rgb * max(sun_l.y, 0.0) * sh + camera.ambient_color.rgb + sky_fill * 0.55)
                + eval_local_lights_simple(gp, vec3<f32>(0.0, 1.0, 0.0), gcol);
            let g_fade = smoothstep(8.5, 22.0, dist_r);
            let sky_match = eval_sky_env(rd, sun_l, horizon_col, zenith_col, ground_bounce, 0.05);
            return vec4<f32>(mix(g_lit, sky_match, g_fade), -1.0);
        }
    }

    return vec4<f32>(0.0, 0.0, 0.0, 0.0);
}

fn trace_scene_reflection(
    ro: vec3<f32>,
    rd: vec3<f32>,
    sun_l: vec3<f32>,
    horizon_col: vec3<f32>,
    zenith_col: vec3<f32>,
    ground_bounce: vec3<f32>,
    sky_fill: vec3<f32>,
) -> vec4<f32> {
    let b1 = trace_scene_reflection_single(ro, rd, sun_l, horizon_col, zenith_col, ground_bounce, sky_fill, -1);
    if (b1.a == 0.0) {
        return vec4<f32>(0.0, 0.0, 0.0, 0.0);
    }
    var col = b1.rgb;
    if (b1.a >= 1.0) {
        let hit_idx = i32(b1.a - 0.5);
        let box_rough = clamp(camera.refl_box_color[hit_idx].a, 0.04, 1.0);
        // Subtle 2nd-bounce blend for glossy/mirror boxes reflecting other blocks & sky
        if (box_rough < 0.35) {
            let inv_m = camera.refl_box_inv[hit_idx];
            let ro_l = (inv_m * vec4<f32>(ro, 1.0)).xyz;
            let rd_l = (inv_m * vec4<f32>(rd, 0.0)).xyz;
            let tt = intersect_unit_box(ro_l, rd_l);
            if (tt.y > tt.x && tt.x > 0.015) {
                let p_hit = ro + rd * tt.x;
                let n_hit = box_hit_normal(ro_l + rd_l * tt.x, inv_m);
                let rd2 = reflect(rd, n_hit);
                let b2 = trace_scene_reflection_single(
                    p_hit + n_hit * 0.035,
                    rd2,
                    sun_l,
                    horizon_col,
                    zenith_col,
                    ground_bounce,
                    sky_fill,
                    hit_idx,
                );
                let bounce_col = select(
                    eval_sky_env(rd2, sun_l, horizon_col, zenith_col, ground_bounce, box_rough),
                    b2.rgb,
                    b2.a != 0.0,
                );
                let w = (1.0 - box_rough / 0.35) * 0.52;
                col = mix(col, bounce_col * mix(vec3<f32>(1.0), camera.refl_box_color[hit_idx].rgb, 0.35), w);
            }
        }
    }
    // Add crisp glowing highlights for Point Lights seen in the reflection
    let pl_count = i32(camera.debug_flags.y + 0.5);
    for (var i = 0; i < 4; i = i + 1) {
        if (i >= pl_count) {
            break;
        }
        let to_pl = camera.point_light_pos[i].xyz - ro;
        let t_proj = dot(to_pl, rd);
        if (t_proj > 0.1) {
            let perp = length(to_pl - rd * t_proj);
            let glow = exp(-perp * perp * 6.0) * camera.point_light_color[i].w * 1.4;
            col += camera.point_light_color[i].rgb * glow;
        }
    }
    return vec4<f32>(col, 1.0);
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    var n = normalize(in.world_normal);
    let roughness = clamp(in.pbr.x, 0.04, 1.0);
    let metallic = clamp(in.pbr.y, 0.0, 1.0);
    let mat_ao = clamp(in.pbr.z, 0.0, 1.0);
    let use_normal_map = in.pbr.w > 0.5;

    if (use_normal_map) {
        // Procedural tangent-free micro-relief bump perturbation for stone/metal surfaces
        let p = in.world_pos * 14.0;
        let bump = vec3<f32>(
            sin(p.y * 1.7 + p.z * 1.3),
            sin(p.z * 1.9 + p.x * 1.1),
            sin(p.x * 1.5 + p.y * 1.4),
        ) * 0.14;
        n = normalize(n + bump);
    }

    let l = normalize(-camera.sun_dir.xyz);
    let v = normalize(camera.camera_pos.xyz - in.world_pos);
    let h = normalize(l + v);

    let ndotl = max(dot(n, l), 0.0);
    let ndotv = max(dot(n, v), 0.0);
    let ndoth = max(dot(n, h), 0.0);
    let vdoth = max(dot(v, h), 0.0);

    // Hemisphere sky/ground irradiance
    let hemi = 0.5 * n.y + 0.5;
    let horizon_col = camera.sky_color.rgb * 2.2 + vec3<f32>(0.16, 0.21, 0.30);
    let sky_fill = mix(vec3<f32>(0.06, 0.075, 0.10), horizon_col + vec3<f32>(0.12, 0.16, 0.24), hemi);

    var base_color = in.color;
    let is_ground = abs(in.world_normal.y) > 0.95 && abs(in.world_pos.y) < 0.15;

    if (is_ground) {
        let coord = in.world_pos.xz;
        let grid = abs(fract(coord - 0.5) - 0.5) / fwidth(coord);
        let line = min(grid.x, grid.y);
        let grid_alpha = 1.0 - min(line, 1.0);

        let major_coord = in.world_pos.xz * 0.2;
        let major_grid = abs(fract(major_coord - 0.5) - 0.5) / fwidth(major_coord);
        let major_line = min(major_grid.x, major_grid.y);
        let major_alpha = 1.0 - min(major_line, 1.0);

        let radial = clamp(1.0 - length(in.world_pos.xz) / 20.0, 0.0, 1.0);
        base_color = mix(base_color, vec3<f32>(0.38, 0.43, 0.52), grid_alpha * 0.34 * radial);
        base_color = mix(base_color, vec3<f32>(0.72, 0.54, 0.34), major_alpha * 0.52 * radial);

        // Soft contact ambient occlusion under central cairn & monolith
        let ao_center = exp(-dot(in.world_pos.xz, in.world_pos.xz) * 0.32) * 0.45;
        let mono_d = in.world_pos.xz - vec2<f32>(-3.2, -2.0);
        let ao_mono = exp(-dot(mono_d, mono_d) * 0.85) * 0.38;
        base_color *= (1.0 - clamp(ao_center + ao_mono, 0.0, 0.6));
    } else {
        // Subtle architectural edge bevel (fades out on smooth/metallic mirrors)
        let ap = abs(in.local_pos);
        let edge_dist = max(max(min(ap.x, ap.y), min(ap.y, ap.z)), min(ap.x, ap.z));
        let edge_glow = smoothstep(0.46, 0.498, edge_dist);
        let bevel_strength = 0.35 * (1.0 - metallic * 0.85) * (0.35 + roughness * 0.65);
        base_color = mix(base_color, base_color * 1.16 + vec3<f32>(0.03), edge_glow * bevel_strength);
    }

    // Cook-Torrance GGX PBR BRDF driven by per-instance roughness, metallic, and AO
    let f0 = mix(vec3<f32>(0.04), base_color, metallic);
    let r_clamp = clamp(roughness, 0.04, 1.0);
    let alpha = r_clamp * r_clamp;
    let alpha2 = alpha * alpha;
    let denom = ndoth * ndoth * (alpha2 - 1.0) + 1.0;
    let d_ggx = alpha2 / max(3.14159265 * denom * denom, 0.0001);
    let k = ((r_clamp + 1.0) * (r_clamp + 1.0)) / 8.0;
    let g_v = ndotv / max(ndotv * (1.0 - k) + k, 0.0001);
    let g_l = ndotl / max(ndotl * (1.0 - k) + k, 0.0001);
    let g = g_v * g_l;
    let fresnel = f0 + (vec3<f32>(1.0) - f0) * pow(1.0 - vdoth, 5.0);
    let rough_fresnel = max(vec3<f32>(1.0 - roughness), f0);
    let fresnel_v = f0 + (rough_fresnel - f0) * pow(1.0 - ndotv, 5.0);
    let specular = (d_ggx * g * fresnel) / max(4.0 * ndotv * ndotl, 0.001);
    let k_d = (vec3<f32>(1.0) - fresnel) * (1.0 - metallic);

    // Analytical sky + sun + ground reflection for true mirror / chrome metallic look
    let refl = reflect(-v, n);
    let zenith_col = camera.sky_color.rgb * vec3<f32>(0.72, 0.90, 1.38) + vec3<f32>(0.04, 0.08, 0.16);
    let ground_bounce = camera.ambient_color.rgb * 0.42 + vec3<f32>(0.04, 0.045, 0.055);
    var env_radiance = eval_sky_env(refl, l, horizon_col, zenith_col, ground_bounce, roughness);

    // Real-time raytraced reflections of scene blocks & ground plane (2-bounce for mirror-to-mirror + shadows + point lights)
    if ((metallic > 0.05 || ndotv < 0.65) && roughness < 0.75) {
        let rt_refl = trace_scene_reflection(
            in.world_pos + n * 0.008,
            refl,
            l,
            horizon_col,
            zenith_col,
            ground_bounce,
            sky_fill,
        );
        if (rt_refl.a > 0.5) {
            let sharpness = pow(1.0 - roughness, 1.85);
            env_radiance = mix(env_radiance, rt_refl.rgb, sharpness);
        }
    }

    let shadow = sample_shadow_pcf(in.light_clip_pos, ndotl);
    let direct_radiance = camera.sun_color.rgb * ndotl * shadow;
    let ambient = (camera.ambient_color.rgb + sky_fill * 0.55) * mat_ao;
    let ibl_strength = mix(0.28, 1.0, metallic) * (1.0 - roughness * roughness * 0.35);
    // Boost neutral Fresnel rim on polished metals so mirror reflections pop crisply
    let mirror_clear = smoothstep(0.75, 1.0, metallic) * smoothstep(0.25, 0.04, roughness);
    let mirror_fresnel = mix(fresnel_v, mix(fresnel_v, vec3<f32>(1.0), 0.25 + 0.55 * pow(1.0 - ndotv, 3.0)), mirror_clear);
    let ibl_spec = env_radiance * mirror_fresnel * ibl_strength * mat_ao;
    var lit = base_color * (k_d * direct_radiance + ambient * (1.0 - metallic))
        + specular * direct_radiance
        + ibl_spec;

    // Real-time local Point / Spot lights (up to 4)
    let pl_count = i32(camera.debug_flags.y + 0.5);
    for (var i = 0; i < 4; i = i + 1) {
        if (i >= pl_count) {
            break;
        }
        let pl_pos = camera.point_light_pos[i].xyz;
        let pl_range = max(camera.point_light_pos[i].w, 0.1);
        let pl_col = camera.point_light_color[i].rgb;
        let pl_intensity = camera.point_light_color[i].w;
        let to_light = pl_pos - in.world_pos;
        let d = length(to_light);
        if (d < pl_range) {
            let pl_l = to_light / max(d, 0.0001);
            let pl_ndotl = max(dot(n, pl_l), 0.0);
            let pl_h = normalize(pl_l + v);
            let pl_ndoth = max(dot(n, pl_h), 0.0);
            let atten_lin = clamp(1.0 - d / pl_range, 0.0, 1.0);
            let atten = atten_lin * atten_lin * pl_intensity;
            let pl_spec = pow(pl_ndoth, mix(96.0, 8.0, roughness)) * (0.18 + metallic * 0.65);
            lit += (base_color * k_d + f0 * pl_spec) * pl_col * (pl_ndotl * atten);
        }
    }

    // Atmospheric distance fog + seamless ground-to-horizon edge fade
    let dist = length(camera.camera_pos.xyz - in.world_pos);
    let dist_fog = clamp((dist - 12.0) / 46.0, 0.0, 1.0);
    var ground_edge_fade = 0.0;
    if (is_ground) {
        ground_edge_fade = smoothstep(8.5, 22.0, length(in.world_pos.xz));
    }
    let fog = max(dist_fog * dist_fog, ground_edge_fade);
    var final_rgb = mix(lit, horizon_col, fog);

    let mode = camera.debug_flags.x;
    if (mode > 3.5) {
        // World-space normal visualization
        return vec4<f32>(n * 0.5 + 0.5, 1.0);
    } else if (mode > 2.5) {
        // Unlit albedo mode
        return vec4<f32>(in.color, 1.0);
    } else if (mode > 0.5) {
        let ap_w = abs(in.local_pos);
        let edge_d = max(max(min(ap_w.x, ap_w.y), min(ap_w.y, ap_w.z)), min(ap_w.x, ap_w.z));
        let fw = max(fwidth(edge_d), 0.002);
        let wire_alpha = smoothstep(0.5 - fw * 2.0, 0.5 - fw * 0.4, edge_d);
        if (mode < 1.5) {
            // Wireframe mode
            let wire_col = mix(vec3<f32>(0.08, 0.10, 0.13), vec3<f32>(0.25, 0.72, 0.98), wire_alpha);
            return vec4<f32>(wire_col, 1.0);
        } else {
            // Shaded+Wire mode
            final_rgb = mix(final_rgb, vec3<f32>(0.18, 0.65, 0.95), wire_alpha * 0.75);
        }
    }

    // Simple ACES-inspired tone-mapping curve for rich contrast
    let mapped = (final_rgb * (2.51 * final_rgb + 0.03)) / (final_rgb * (2.43 * final_rgb + 0.59) + 0.14);
    return vec4<f32>(clamp(mapped, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
