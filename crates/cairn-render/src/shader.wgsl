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
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) local_pos: vec3<f32>,
    @location(3) color: vec3<f32>,
    @location(4) light_clip_pos: vec4<f32>,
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

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let n = normalize(in.world_normal);
    let l = normalize(-camera.sun_dir.xyz);
    let v = normalize(camera.camera_pos.xyz - in.world_pos);
    let h = normalize(l + v);

    let ndotl = max(dot(n, l), 0.0);
    let ndotv = max(dot(n, v), 0.0);
    let ndoth = max(dot(n, h), 0.0);

    // Schlick Fresnel + GGX-like specular lobe
    let fresnel = 0.04 + 0.96 * pow(1.0 - ndotv, 5.0);
    let spec = pow(ndoth, 48.0) * (0.25 + fresnel * 0.85) * ndotl;

    // Hemisphere sky/ground irradiance
    let hemi = 0.5 * n.y + 0.5;
    let horizon_col = camera.sky_color.rgb * 2.2 + vec3<f32>(0.16, 0.21, 0.30);
    let sky_fill = mix(vec3<f32>(0.06, 0.075, 0.10), horizon_col + vec3<f32>(0.12, 0.16, 0.24), hemi);

    var base_color = in.color;
    let is_ground = abs(n.y) > 0.95 && abs(in.world_pos.y) < 0.15;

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
        // Subtle procedural stone/architectural grain & crisp edge bevel highlight
        let grain_seed = floor(in.world_pos * 18.0);
        let grain = fract(sin(dot(grain_seed, vec3<f32>(12.9898, 78.233, 37.719))) * 43758.5453);
        base_color *= (0.96 + grain * 0.07);

        let ap = abs(in.local_pos);
        let edge_dist = max(max(min(ap.x, ap.y), min(ap.y, ap.z)), min(ap.x, ap.z));
        let edge_glow = smoothstep(0.45, 0.498, edge_dist);
        base_color = mix(base_color, base_color * 1.20 + vec3<f32>(0.045), edge_glow * 0.60);
    }

    let shadow = sample_shadow_pcf(in.light_clip_pos, ndotl);
    let direct = camera.sun_color.rgb * ndotl * shadow;
    let lit = base_color * (camera.ambient_color.rgb + sky_fill * 0.55 + direct)
        + camera.sun_color.rgb * spec * shadow
        + horizon_col * fresnel * 0.14;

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
