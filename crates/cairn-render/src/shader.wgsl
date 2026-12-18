struct CameraUniform {
    view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    sun_dir: vec4<f32>,
    sun_color: vec4<f32>,
    ambient_color: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> camera: CameraUniform;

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
    @location(2) color: vec3<f32>,
};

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
    out.color = inst.color.rgb;
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let n = normalize(in.world_normal);
    let l = normalize(-camera.sun_dir.xyz);
    let v = normalize(camera.camera_pos.xyz - in.world_pos);
    let h = normalize(l + v);

    let ndotl = max(dot(n, l), 0.0);
    let spec = pow(max(dot(n, h), 0.0), 32.0) * 0.28;

    // Subtle hemisphere sky/ground fill for realistic 3D depth.
    let hemi = 0.5 * n.y + 0.5;
    let sky_fill = mix(vec3<f32>(0.08, 0.09, 0.11), vec3<f32>(0.22, 0.27, 0.35), hemi);

    let direct = camera.sun_color.rgb * ndotl;
    let lit = in.color * (camera.ambient_color.rgb + sky_fill * 0.45 + direct)
        + camera.sun_color.rgb * spec * ndotl;

    // Distance fog into atmospheric horizon.
    let dist = length(camera.camera_pos.xyz - in.world_pos);
    let fog = clamp((dist - 18.0) / 85.0, 0.0, 1.0);
    let fog_color = vec3<f32>(0.06, 0.075, 0.095);
    let final_rgb = mix(lit, fog_color, fog);

    return vec4<f32>(final_rgb, 1.0);
}
