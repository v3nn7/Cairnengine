// Leading members of Cairn CameraUniform. Trailing light and proxy arrays
// are intentionally unused, so the existing larger binding remains valid.
struct CaSkyCamera {
    view_proj: mat4x4f,
    inv_view_proj: mat4x4f,
    light_view_proj: mat4x4f,
    camera_pos: vec4f,
    sun_dir: vec4f,
    sun_color: vec4f,
    ambient_color: vec4f,
    sky_color: vec4f,
}

@group(0) @binding(0) var<uniform> camera: CaSkyCamera;

struct CaSkyOutput {
    @builtin(position) position: vec4f,
    @location(0) ndc: vec2f,
}

@vertex
fn vs_sky(@builtin(vertex_index) i: u32) -> CaSkyOutput {
    let ndc = vec2f(f32((i << 1u) & 2u), f32(i & 2u)) * 2.0 - 1.0;
    return CaSkyOutput(vec4f(ndc, 1.0, 1.0), ndc);
}

@fragment
fn fs_sky(input: CaSkyOutput) -> @location(0) vec4f {
    let p = camera.inv_view_proj * vec4f(input.ndc, 0.0, 1.0);
    let q = camera.inv_view_proj * vec4f(input.ndc, 1.0, 1.0);
    // Homogeneous difference also works for an infinite far plane (q.w = 0).
    let ray = ca_unit(q.xyz * p.w - p.xyz * q.w);
    let pixel = max(length(dpdx(ray)), length(dpdy(ray)));
    let air = ca_air(camera.camera_pos.y, camera.sun_dir.xyz, camera.sun_color.rgb,
                     camera.sky_color.rgb, camera.ambient_color.rgb);
    let hdr = ca_sky(air, ray, pixel);
    // Match the current scene's single tone map into an sRGB render target.
    let mapped = (hdr * (2.51 * hdr + 0.03)) / (hdr * (2.43 * hdr + 0.59) + 0.14);
    return vec4f(clamp(mapped, vec3f(0.0), vec3f(1.0)), 1.0);
}
