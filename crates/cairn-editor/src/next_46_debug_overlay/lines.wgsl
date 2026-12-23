// Editor overlay, after the scene's tone mapping. Colors are display-linear.
@group(0) @binding(0) var<uniform> view_proj: mat4x4<f32>;

struct LineVertex {
    @builtin(position) clip: vec4<f32>,
    @location(0) color: vec4<f32>,
}

@vertex
fn vs_lines(@location(0) world: vec3<f32>, @location(1) color: vec4<f32>) -> LineVertex {
    return LineVertex(view_proj * vec4<f32>(world, 1.0), color);
}

@fragment
fn fs_lines(input: LineVertex) -> @location(0) vec4<f32> {
    return input.color;
}
