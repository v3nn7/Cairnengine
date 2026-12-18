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

fn trace_scene_reflection(
    ro: vec3<f32>,
    rd: vec3<f32>,
    sun_l: vec3<f32>,
    horizon_col: vec3<f32>,
    sky_fill: vec3<f32>,
) -> vec4<f32> {
    var best_t = 1e9;
    var hit_col = vec3<f32>(0.0);
    var hit = false;

    let box_count = i32(camera.debug_flags.z + 0.5);
    for (var i = 0; i < 16; i = i + 1) {
        if (i >= box_count) {
            break;
        }
        let inv_m = camera.refl_box_inv[i];
        let ro_l = (inv_m * vec4<f32>(ro, 1.0)).xyz;
        let rd_l = (inv_m * vec4<f32>(rd, 0.0)).xyz;
        let hit_tt = intersect_unit_box(ro_l, rd_l);
        if (hit_tt.y > hit_tt.x && hit_tt.x > 0.01 && hit_tt.x < best_t) {
            best_t = hit_tt.x;
            let p_l = ro_l + rd_l * hit_tt.x;
            let ap = abs(p_l);
            var n_l = vec3<f32>(0.0, 1.0, 0.0);
            if (ap.x >= ap.y && ap.x >= ap.z) {
                n_l = vec3<f32>(sign(p_l.x), 0.0, 0.0);
            } else if (ap.y >= ap.x && ap.y >= ap.z) {
                n_l = vec3<f32>(0.0, sign(p_l.y), 0.0);
            } else {
                n_l = vec3<f32>(0.0, 0.0, sign(p_l.z));
            }
            let n_w = normalize((transpose(inv_m) * vec4<f32>(n_l, 0.0)).xyz);
            let box_ndotl = max(dot(n_w, sun_l), 0.0);
            let albedo = camera.refl_box_color[i].rgb;
            let box_lit = albedo * (camera.sun_color.rgb * box_ndotl * 0.9 + camera.ambient_color.rgb + sky_fill * 0.55);
            hit_col = box_lit;
            hit = true;
        }
    }

    // Intersect analytical ground plane (y = 0.0) with crisp grid lines
    if (rd.y < -0.001) {
        let tg = -ro.y / rd.y;
        if (tg > 0.02 && tg < best_t) {
            best_t = tg;
            let gp = ro + rd * tg;
            var gcol = vec3<f32>(0.18, 0.21, 0.26);
            let g_minor = abs(fract(gp.xz - 0.5) - 0.5);
            let g_major = abs(fract(gp.xz * 0.2 - 0.5) - 0.5);
            let minor_hit = smoothstep(0.035, 0.0, min(g_minor.x, g_minor.y));
            let major_hit = smoothstep(0.015, 0.0, min(g_major.x, g_major.y));
            let radial = clamp(1.0 - length(gp.xz) / 20.0, 0.0, 1.0);
            gcol = mix(gcol, vec3<f32>(0.38, 0.43, 0.52), minor_hit * 0.55 * radial);
            gcol = mix(gcol, vec3<f32>(0.72, 0.54, 0.34), major_hit * 0.72 * radial);
            let g_lit = gcol * (camera.sun_color.rgb * max(sun_l.y, 0.0) + camera.ambient_color.rgb + sky_fill * 0.4);
            let g_fade = smoothstep(8.5, 22.0, length(gp.xz));
            hit_col = mix(g_lit, horizon_col, g_fade);
            hit = true;
        }
    }

    return vec4<f32>(hit_col, select(0.0, 1.0, hit));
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
    let sky_t = clamp(refl.y * 1.4, 0.0, 1.0);
    let horizon_band = exp(-abs(refl.y) * mix(16.0, 3.0, roughness));
    let upper_env = mix(horizon_col * 1.25, zenith_col, sky_t);
    let refl_sun_cos = max(dot(refl, l), 0.0);
    let sun_sharp = pow(refl_sun_cos, mix(512.0, 12.0, roughness)) * mix(4.5, 0.35, roughness);
    let sun_halo = pow(refl_sun_cos, mix(32.0, 4.0, roughness)) * 0.35;
    let env_sharp = select(
        mix(horizon_col * 0.95, ground_bounce, clamp(-refl.y * 3.0, 0.0, 1.0)),
        upper_env,
        refl.y >= 0.0,
    ) + horizon_col * horizon_band * 0.45 + camera.sun_color.rgb * (sun_sharp + sun_halo);
    let env_blur = mix(ground_bounce, (zenith_col + horizon_col) * 0.5, 0.5 + 0.5 * refl.y);
    var env_radiance = mix(env_sharp, env_blur, roughness * roughness);

    // Real-time raytraced reflections of scene blocks & ground plane for glossy/metallic surfaces
    if (metallic > 0.05 && roughness < 0.75) {
        let rt_refl = trace_scene_reflection(in.world_pos + n * 0.035, refl, l, horizon_col, sky_fill);
        if (rt_refl.a > 0.5) {
            let sharpness = (1.0 - roughness) * (1.0 - roughness);
            env_radiance = mix(env_radiance, rt_refl.rgb, sharpness);
        }
    }

    let shadow = sample_shadow_pcf(in.light_clip_pos, ndotl);
    let direct_radiance = camera.sun_color.rgb * ndotl * shadow;
    let ambient = (camera.ambient_color.rgb + sky_fill * 0.55) * mat_ao;
    let ibl_strength = mix(0.22, 1.0, metallic) * (1.0 - roughness * 0.45);
    let ibl_spec = env_radiance * fresnel_v * ibl_strength * mat_ao;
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
