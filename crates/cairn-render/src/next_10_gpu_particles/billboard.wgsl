// Prefix of SceneRenderer's CameraUniform. These columns transform clip-space
// X/Y displacement into world directions for both perspective and orthographic views.
struct Camera {
    view_proj: mat4x4f,
    inv_view_proj: mat4x4f,
}

@group(0) @binding(0) var<uniform> camera: Camera;

struct Vertex {
    @builtin(position) position: vec4f,
    @location(0) local: vec2f,
    @location(1) color: vec4f,
}

@vertex
fn billboard(@builtin(vertex_index) index: u32,
             @location(0) center_size: vec4f,
             @location(1) color: vec4f) -> Vertex {
    let corners = array<vec2f, 6>(
        vec2f(-1, -1), vec2f(1, -1), vec2f(1, 1),
        vec2f(-1, -1), vec2f(1, 1), vec2f(-1, 1)
    );
    let local = corners[index];
    let right = normalize(camera.inv_view_proj[0].xyz);
    let up = normalize(camera.inv_view_proj[1].xyz);
    let world = center_size.xyz + 0.5 * center_size.w * (local.x * right + local.y * up);
    return Vertex(camera.view_proj * vec4f(world, 1.0), local, color);
}

@fragment
fn disc(input: Vertex) -> @location(0) vec4f {
    let weight = 1.0 - smoothstep(0.0, 1.0, dot(input.local, input.local));
    // Linear additive RGB is independent of the order of the compacted instances.
    return vec4f(input.color.rgb * (clamp(input.color.a, 0.0, 1.0) * weight), 0.0);
}
