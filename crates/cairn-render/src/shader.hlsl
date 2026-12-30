// HLSL reference shader for Cairn Engine 3D SceneRenderer (1:1 parity with shader.wgsl).
// Note: wgpu/naga accepts WGSL, GLSL, or SPIR-V natively (no built-in HLSL frontend).
// Compile with DXC to SPIR-V (`dxc -spirv -T vs_6_0 -E vs_main ...`) when targeting SPIR-V pipelines.

cbuffer CameraUniform : register(b0, space0)
{
    float4x4 view_proj;
    float4x4 inv_view_proj;
    float4x4 light_view_proj;
    float4 camera_pos;
    float4 sun_dir;
    float4 sun_color;
    float4 ambient_color;
    float4 sky_color;
    float4 debug_flags;
    float4 point_light_pos[4];
    float4 point_light_color[4];
    float4x4 refl_box_inv[16];
    float4 refl_box_color[16];
};

Texture2D<float> shadow_map : register(t0, space1);
SamplerComparisonState shadow_sampler : register(s1, space1);

struct VertexInput
{
    float3 position : POSITION;
    float3 normal   : NORMAL;
    float4 model_0  : TEXCOORD0;
    float4 model_1  : TEXCOORD1;
    float4 model_2  : TEXCOORD2;
    float4 model_3  : TEXCOORD3;
    float4 color    : COLOR0;
    float4 pbr      : TEXCOORD4;
};

struct VertexOutput
{
    float4 clip_position  : SV_Position;
    float3 world_pos      : TEXCOORD0;
    float3 world_normal   : TEXCOORD1;
    float3 local_pos      : TEXCOORD2;
    float3 color          : COLOR0;
    float4 light_clip_pos : TEXCOORD3;
    float4 pbr            : TEXCOORD4;
};

float4 vs_shadow(VertexInput input) : SV_Position
{
    float4x4 model = float4x4(
        input.model_0,
        input.model_1,
        input.model_2,
        input.model_3
    );
    float4 world_pos4 = mul(float4(input.position, 1.0), model);
    return mul(world_pos4, light_view_proj);
}

VertexOutput vs_main(VertexInput input)
{
    float4x4 model = float4x4(
        input.model_0,
        input.model_1,
        input.model_2,
        input.model_3
    );

    float4 world_pos4 = mul(float4(input.position, 1.0), model);
    float3 world_normal = normalize(mul(float4(input.normal, 0.0), model).xyz);

    VertexOutput output;
    output.clip_position = mul(world_pos4, view_proj);
    output.world_pos = world_pos4.xyz;
    output.world_normal = world_normal;
    output.local_pos = input.position;
    output.color = input.color.rgb;
    output.light_clip_pos = mul(world_pos4, light_view_proj);
    output.pbr = input.pbr;
    return output;
}

float sample_shadow_pcf(float4 light_clip_pos, float ndotl)
{
    float3 proj = light_clip_pos.xyz / max(light_clip_pos.w, 0.0001);
    float2 uv = float2(proj.x * 0.5 + 0.5, 0.5 - proj.y * 0.5);
    if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0 || proj.z < 0.0 || proj.z > 1.0)
    {
        return 1.0;
    }

    float bias = max(0.0018 * (1.0 - ndotl), 0.00045);
    float texel = 1.0 / 2048.0;
    float sum = 0.0;
    [unroll]
    for (int y = -1; y <= 1; y++)
    {
        [unroll]
        for (int x = -1; x <= 1; x++)
        {
            float2 offset = float2((float)x, (float)y) * texel;
            sum += shadow_map.SampleCmpLevelZero(shadow_sampler, uv + offset, proj.z - bias);
        }
    }
    return sum / 9.0;
}

float2 intersect_unit_box(float3 ro_l, float3 rd_l)
{
    float3 inv_d = 1.0 / rd_l;
    float3 t0 = (-0.5 - ro_l) * inv_d;
    float3 t1 = (0.5 - ro_l) * inv_d;
    float3 tmin_v = min(t0, t1);
    float3 tmax_v = max(t0, t1);
    float tmin = max(max(tmin_v.x, tmin_v.y), tmin_v.z);
    float tmax = min(min(tmax_v.x, tmax_v.y), tmax_v.z);
    return float2(tmin, tmax);
}

float4 trace_scene_reflection(float3 ro, float3 rd, float3 sun_l, float3 horizon_col, float3 sky_fill)
{
    float best_t = 1e9;
    float3 hit_col = float3(0.0, 0.0, 0.0);
    bool hit = false;

    int box_count = (int)(debug_flags.z + 0.5);
    for (int i = 0; i < 16; i++)
    {
        if (i >= box_count) { break; }
        float4x4 inv_m = refl_box_inv[i];
        float3 ro_l = mul(inv_m, float4(ro, 1.0)).xyz;
        float3 rd_l = mul(inv_m, float4(rd, 0.0)).xyz;
        float2 hit_tt = intersect_unit_box(ro_l, rd_l);
        if (hit_tt.y > hit_tt.x && hit_tt.x > 0.01 && hit_tt.x < best_t)
        {
            best_t = hit_tt.x;
            float3 p_l = ro_l + rd_l * hit_tt.x;
            float3 ap = abs(p_l);
            float3 n_l = float3(0.0, 1.0, 0.0);
            if (ap.x >= ap.y && ap.x >= ap.z) { n_l = float3(sign(p_l.x), 0.0, 0.0); }
            else if (ap.y >= ap.x && ap.y >= ap.z) { n_l = float3(0.0, sign(p_l.y), 0.0); }
            else { n_l = float3(0.0, 0.0, sign(p_l.z)); }
            float3 n_w = normalize(mul(transpose(inv_m), float4(n_l, 0.0)).xyz);
            float box_ndotl = max(dot(n_w, sun_l), 0.0);
            float3 albedo = refl_box_color[i].rgb;
            hit_col = albedo * (sun_color.rgb * box_ndotl * 0.9 + ambient_color.rgb + sky_fill * 0.55);
            hit = true;
        }
    }

    if (rd.y < -0.001)
    {
        float tg = -ro.y / rd.y;
        if (tg > 0.02 && tg < best_t)
        {
            best_t = tg;
            float3 gp = ro + rd * tg;
            float3 gcol = float3(0.18, 0.21, 0.26);
            float2 g_minor = abs(frac(gp.xz - 0.5) - 0.5);
            float2 g_major = abs(frac(gp.xz * 0.2 - 0.5) - 0.5);
            float minor_hit = smoothstep(0.035, 0.0, min(g_minor.x, g_minor.y));
            float major_hit = smoothstep(0.015, 0.0, min(g_major.x, g_major.y));
            float radial = clamp(1.0 - length(gp.xz) / 20.0, 0.0, 1.0);
            gcol = lerp(gcol, float3(0.38, 0.43, 0.52), minor_hit * 0.55 * radial);
            gcol = lerp(gcol, float3(0.72, 0.54, 0.34), major_hit * 0.72 * radial);
            float3 g_lit = gcol * (sun_color.rgb * max(sun_l.y, 0.0) + ambient_color.rgb + sky_fill * 0.4);
            float g_fade = smoothstep(8.5, 22.0, length(gp.xz));
            hit_col = lerp(g_lit, horizon_col, g_fade);
            hit = true;
        }
    }

    return float4(hit_col, hit ? 1.0 : 0.0);
}

float4 fs_main(VertexOutput input) : SV_Target0
{
    float3 n = normalize(input.world_normal);
    float roughness = clamp(input.pbr.x, 0.04, 1.0);
    float metallic = clamp(input.pbr.y, 0.0, 1.0);
    float mat_ao = clamp(input.pbr.z, 0.0, 1.0);
    bool use_normal_map = input.pbr.w > 0.5;

    if (use_normal_map)
    {
        float3 p = input.world_pos * 14.0;
        float3 bump = float3(
            sin(p.y * 1.7 + p.z * 1.3),
            sin(p.z * 1.9 + p.x * 1.1),
            sin(p.x * 1.5 + p.y * 1.4)
        ) * 0.14;
        n = normalize(n + bump);
    }

    float3 l = normalize(-sun_dir.xyz);
    float3 v = normalize(camera_pos.xyz - input.world_pos);
    float3 h = normalize(l + v);

    float ndotl = max(dot(n, l), 0.0);
    float ndotv = max(dot(n, v), 0.0);
    float ndoth = max(dot(n, h), 0.0);
    float vdoth = max(dot(v, h), 0.0);

    // Hemisphere sky/ground irradiance
    float hemi = 0.5 * n.y + 0.5;
    float3 horizon_col = sky_color.rgb * 2.2 + float3(0.16, 0.21, 0.30);
    float3 sky_fill = lerp(float3(0.06, 0.075, 0.10), horizon_col + float3(0.12, 0.16, 0.24), hemi);

    float3 base_color = input.color;
    bool is_ground = abs(input.world_normal.y) > 0.95 && abs(input.world_pos.y) < 0.15;

    if (is_ground)
    {
        float2 coord = input.world_pos.xz;
        float2 grid = abs(frac(coord - 0.5) - 0.5) / fwidth(coord);
        float line_v = min(grid.x, grid.y);
        float grid_alpha = 1.0 - min(line_v, 1.0);

        float2 major_coord = input.world_pos.xz * 0.2;
        float2 major_grid = abs(frac(major_coord - 0.5) - 0.5) / fwidth(major_coord);
        float major_line = min(major_grid.x, major_grid.y);
        float major_alpha = 1.0 - min(major_line, 1.0);

        float radial = clamp(1.0 - length(input.world_pos.xz) / 20.0, 0.0, 1.0);
        base_color = lerp(base_color, float3(0.38, 0.43, 0.52), grid_alpha * 0.34 * radial);
        base_color = lerp(base_color, float3(0.72, 0.54, 0.34), major_alpha * 0.52 * radial);

        // Soft contact ambient occlusion under central cairn & monolith
        float ao_center = exp(-dot(input.world_pos.xz, input.world_pos.xz) * 0.32) * 0.45;
        float2 mono_d = input.world_pos.xz - float2(-3.2, -2.0);
        float ao_mono = exp(-dot(mono_d, mono_d) * 0.85) * 0.38;
        base_color *= (1.0 - clamp(ao_center + ao_mono, 0.0, 0.6));
    }
    else
    {
        // Subtle architectural edge bevel (fades out on smooth/metallic mirrors)
        float3 ap = abs(input.local_pos);
        float edge_dist = max(max(min(ap.x, ap.y), min(ap.y, ap.z)), min(ap.x, ap.z));
        float edge_glow = smoothstep(0.46, 0.498, edge_dist);
        float bevel_strength = 0.35 * (1.0 - metallic * 0.85) * (0.35 + roughness * 0.65);
        base_color = lerp(base_color, base_color * 1.16 + float3(0.03, 0.03, 0.03), edge_glow * bevel_strength);
    }

    // Cook-Torrance GGX PBR BRDF driven by per-instance roughness, metallic, and AO
    float3 f0 = lerp(float3(0.04, 0.04, 0.04), base_color, metallic);
    float r_clamp = clamp(roughness, 0.04, 1.0);
    float alpha = r_clamp * r_clamp;
    float alpha2 = alpha * alpha;
    float denom = ndoth * ndoth * (alpha2 - 1.0) + 1.0;
    float d_ggx = alpha2 / max(3.14159265 * denom * denom, 0.0001);
    float k = ((r_clamp + 1.0) * (r_clamp + 1.0)) / 8.0;
    float g_v = ndotv / max(ndotv * (1.0 - k) + k, 0.0001);
    float g_l = ndotl / max(ndotl * (1.0 - k) + k, 0.0001);
    float g = g_v * g_l;
    float3 fresnel = f0 + (float3(1.0, 1.0, 1.0) - f0) * pow(1.0 - vdoth, 5.0);
    float3 rough_fresnel = max(float3(1.0 - roughness, 1.0 - roughness, 1.0 - roughness), f0);
    float3 fresnel_v = f0 + (rough_fresnel - f0) * pow(1.0 - ndotv, 5.0);
    float3 specular = (d_ggx * g * fresnel) / max(4.0 * ndotv * ndotl, 0.001);
    float3 k_d = (float3(1.0, 1.0, 1.0) - fresnel) * (1.0 - metallic);

    // Analytical sky + sun + ground reflection for true mirror / chrome metallic look
    float3 refl = reflect(-v, n);
    float3 zenith_col = sky_color.rgb * float3(0.72, 0.90, 1.38) + float3(0.04, 0.08, 0.16);
    float3 ground_bounce = ambient_color.rgb * 0.42 + float3(0.04, 0.045, 0.055);
    float sky_t = clamp(refl.y * 1.4, 0.0, 1.0);
    float horizon_band = exp(-abs(refl.y) * lerp(16.0, 3.0, roughness));
    float3 upper_env = lerp(horizon_col * 1.25, zenith_col, sky_t);
    float refl_sun_cos = max(dot(refl, l), 0.0);
    float sun_sharp = pow(refl_sun_cos, lerp(512.0, 12.0, roughness)) * lerp(4.5, 0.35, roughness);
    float sun_halo = pow(refl_sun_cos, lerp(32.0, 4.0, roughness)) * 0.35;
    float3 env_sharp = ((refl.y >= 0.0)
        ? upper_env
        : lerp(horizon_col * 0.95, ground_bounce, clamp(-refl.y * 3.0, 0.0, 1.0)))
        + horizon_col * horizon_band * 0.45 + sun_color.rgb * (sun_sharp + sun_halo);
    float3 env_blur = lerp(ground_bounce, (zenith_col + horizon_col) * 0.5, 0.5 + 0.5 * refl.y);
    float3 env_radiance = lerp(env_sharp, env_blur, roughness * roughness);

    if (metallic > 0.05 && roughness < 0.75)
    {
        float4 rt_refl = trace_scene_reflection(input.world_pos + n * 0.035, refl, l, horizon_col, sky_fill);
        if (rt_refl.a > 0.5)
        {
            float sharpness = (1.0 - roughness) * (1.0 - roughness);
            env_radiance = lerp(env_radiance, rt_refl.rgb, sharpness);
        }
    }

    float shadow = sample_shadow_pcf(input.light_clip_pos, ndotl);
    float3 direct_radiance = sun_color.rgb * ndotl * shadow;
    float3 ambient = (ambient_color.rgb + sky_fill * 0.55) * mat_ao;
    float ibl_strength = lerp(0.22, 1.0, metallic) * (1.0 - roughness * 0.45);
    float3 ibl_spec = env_radiance * fresnel_v * ibl_strength * mat_ao;
    float3 lit = base_color * (k_d * direct_radiance + ambient * (1.0 - metallic))
        + specular * direct_radiance
        + ibl_spec;

    // The four legacy slots. Additional lights use the runtime WGSL pipeline.
    int pl_count = (int)(debug_flags.y + 0.5);
    [unroll]
    for (int i = 0; i < 4; i++)
    {
        if (i < pl_count)
        {
            float3 pl_pos = point_light_pos[i].xyz;
            float pl_range = max(point_light_pos[i].w, 0.1);
            float3 pl_col = point_light_color[i].rgb;
            float pl_intensity = point_light_color[i].w;
            float3 to_light = pl_pos - input.world_pos;
            float d = length(to_light);
            if (d < pl_range)
            {
                float3 pl_l = to_light / max(d, 0.0001);
                float pl_ndotl = max(dot(n, pl_l), 0.0);
                float3 pl_h = normalize(pl_l + v);
                float pl_ndoth = max(dot(n, pl_h), 0.0);
                float atten_lin = clamp(1.0 - d / pl_range, 0.0, 1.0);
                float atten = atten_lin * atten_lin * pl_intensity;
                float pl_spec = pow(pl_ndoth, lerp(96.0, 8.0, roughness)) * (0.18 + metallic * 0.65);
                lit += (base_color * k_d + f0 * pl_spec) * pl_col * (pl_ndotl * atten);
            }
        }
    }

    float dist = length(camera_pos.xyz - input.world_pos);
    float dist_fog = clamp((dist - 12.0) / 46.0, 0.0, 1.0);
    float ground_edge_fade = is_ground ? smoothstep(8.5, 22.0, length(input.world_pos.xz)) : 0.0;
    float fog = max(dist_fog * dist_fog, ground_edge_fade);
    float3 final_rgb = lerp(lit, horizon_col, fog);

    float mode = debug_flags.x;
    if (mode > 6.5) return float4(shadow.xxx, 1.0);
    if (mode > 5.5) {
        float3 energy = max(base_color * ambient * (1.0 - metallic), 0.0);
        return float4(energy / (1.0 + energy), 1.0);
    }
    if (mode > 4.5) {
        float3 x = mul(float4(1,0,0,0), inv_view_proj).xyz;
        float3 y = mul(float4(0,1,0,0), inv_view_proj).xyz;
        float z = max(dot(input.world_pos - camera_pos.xyz, -normalize(cross(x, y))), 0.0);
        return float4((z / (z + 10.0)).xxx, 1.0);
    }
    if (mode > 3.5)
    {
        return float4(n * 0.5 + 0.5, 1.0);
    }
    if (mode > 2.5)
    {
        return float4(input.color, 1.0);
    }
    if (mode > 0.5)
    {
        float3 ap_w = abs(input.local_pos);
        float edge_d = max(max(min(ap_w.x, ap_w.y), min(ap_w.y, ap_w.z)), min(ap_w.x, ap_w.z));
        float fw = max(fwidth(edge_d), 0.002);
        float wire_alpha = smoothstep(0.5 - fw * 2.0, 0.5 - fw * 0.4, edge_d);
        if (mode < 1.5)
        {
            return float4(lerp(float3(0.08, 0.10, 0.13), float3(0.25, 0.72, 0.98), wire_alpha), 1.0);
        }
        final_rgb = lerp(final_rgb, float3(0.18, 0.65, 0.95), wire_alpha * 0.75);
    }

    // Simple ACES-inspired tone-mapping curve
    float3 mapped = (final_rgb * (2.51 * final_rgb + 0.03)) / (final_rgb * (2.43 * final_rgb + 0.59) + 0.14);
    return float4(clamp(mapped, float3(0.0, 0.0, 0.0), float3(1.0, 1.0, 1.0)), 1.0);
}
