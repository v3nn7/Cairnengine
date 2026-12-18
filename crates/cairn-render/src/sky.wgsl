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

struct SkyOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

@vertex
fn vs_sky(@builtin(vertex_index) idx: u32) -> SkyOutput {
    // Fullscreen triangle covering [-1, 1]^2
    let x = f32((idx << 1u) & 2u) * 2.0 - 1.0;
    let y = f32(idx & 2u) * 2.0 - 1.0;
    var out: SkyOutput;
    out.clip_pos = vec4<f32>(x, y, 1.0, 1.0);
    out.ndc = vec2<f32>(x, y);
    return out;
}

@fragment
fn fs_sky(in: SkyOutput) -> @location(0) vec4<f32> {
    let near_p = camera.inv_view_proj * vec4<f32>(in.ndc, 0.0, 1.0);
    let far_p = camera.inv_view_proj * vec4<f32>(in.ndc, 1.0, 1.0);
    let world_near = near_p.xyz / near_p.w;
    let world_far = far_p.xyz / far_p.w;
    let ray_dir = normalize(world_far - world_near);

    let up = clamp(ray_dir.y, -1.0, 1.0);
    let horizon_col = camera.sky_color.rgb * 2.6 + vec3<f32>(0.16, 0.21, 0.29);
    let zenith_col = camera.sky_color.rgb * 0.9 + vec3<f32>(0.05, 0.08, 0.15);
    let ground_col = vec3<f32>(0.07, 0.08, 0.10);

    var sky = mix(horizon_col, zenith_col, pow(max(up, 0.0), 0.50));
    if (up < 0.0) {
        sky = mix(horizon_col, ground_col, pow(-up, 0.42));
    }

    // Subtle luminous horizon band
    let horizon_band = exp(-abs(up) * 9.0) * 0.14;
    sky += vec3<f32>(0.35, 0.48, 0.65) * horizon_band;

    // Soft sun disc + atmospheric Mie glow
    let sun_l = normalize(-camera.sun_dir.xyz);
    let sun_dot = max(dot(ray_dir, sun_l), 0.0);
    let sun_halo = pow(sun_dot, 12.0) * 0.32;
    let sun_disc = smoothstep(0.997, 0.9994, sun_dot) * 2.0;
    sky += camera.sun_color.rgb * (sun_halo + sun_disc);

    let mapped = (sky * (2.51 * sky + 0.03)) / (sky * (2.43 * sky + 0.59) + 0.14);
    return vec4<f32>(clamp(mapped, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
