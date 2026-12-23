// Instanced ghost pass. Matrix uses the same floating origin as Preview::instances.
@group(0) @binding(0) var<uniform> clip_from_relative: mat4x4<f32>;

struct Ghost {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) flags: i32,
}

@vertex
fn vs_structure(
    @location(0) corner: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) cell: vec4<i32>,
) -> Ghost {
    var ghost: Ghost;
    ghost.clip = clip_from_relative * vec4<f32>(vec3<f32>(cell.xyz) + corner, 1.0);
    ghost.uv = uv;
    ghost.flags = cell.w;
    return ghost;
}

@fragment
fn fs_structure(ghost: Ghost) -> @location(0) vec4<f32> {
    let d = min(ghost.uv, vec2<f32>(1.0) - ghost.uv);
    let pixels = d / max(fwidth(ghost.uv), vec2<f32>(0.00001));
    let edge = 1.0 - smoothstep(0.5, 1.75, min(pixels.x, pixels.y));
    let free = vec3<f32>(0.025, 0.68, 0.45);
    let no_footing = vec3<f32>(1.0, 0.48, 0.025);
    let blocked = vec3<f32>(0.98, 0.045, 0.075);
    let supported = select(free, no_footing, (ghost.flags & 2) != 0);
    let tint = select(supported, blocked, (ghost.flags & 1) != 0);
    return vec4<f32>(tint * (0.7 + 0.3 * edge), 0.22 + 0.64 * edge);
}
