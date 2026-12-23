// Vertex inputs follow Vertex and InstanceRaw. No camera or sun bindings.
@group(0) @binding(0) var<uniform> local_clip: mat4x4<f32>;

@vertex
fn local_depth(
    @location(0) p: vec3<f32>,
    @location(2) c0: vec4<f32>,
    @location(3) c1: vec4<f32>,
    @location(4) c2: vec4<f32>,
    @location(5) c3: vec4<f32>
) -> @builtin(position) vec4<f32> {
    let model = mat4x4<f32>(c0, c1, c2, c3);
    return local_clip * (model * vec4<f32>(p, 1.0));
}

// With depth compare Always and the tile scissor, reset only the dirty interior.
// An attachment-level clear here would destroy all resident shadows.
@vertex
fn local_clear(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 1.0, 1.0);
}
