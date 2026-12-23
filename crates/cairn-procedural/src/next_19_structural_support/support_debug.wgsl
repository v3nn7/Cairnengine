// One instance per member. Bits 0..2 encode +XYZ adjacency. Each link
// is emitted once. Short strokes keep isolated members visible.
@group(0) @binding(0) var<uniform> view_projection: mat4x4<f32>;

struct SupportVertex {
    @builtin(position) position: vec4<f32>,
    @location(0) color: vec3<f32>,
}

@vertex
fn vs_support(
    @builtin(vertex_index) vertex: u32,
    @location(0) member: vec4<f32>,
) -> SupportVertex {
    let axis = vertex / 2u;
    let flags = u32(member.w);
    let connected = (flags & (1u << axis)) != 0u;
    let extent = select(0.12, 1.0, connected);
    var p = member.xyz + vec3<f32>(0.5);
    p[axis] += select(-0.12, extent, (vertex & 1u) != 0u);

    var color = vec3<f32>(1.0, 0.12, 0.04); // unsupported
    if ((flags & 16u) != 0u) {
        color = vec3<f32>(0.12, 1.0, 0.35); // foundation contact
    } else if ((flags & 8u) != 0u) {
        color = vec3<f32>(0.08, 0.7, 1.0); // connected
    }
    return SupportVertex(view_projection * vec4<f32>(p, 1.0), color);
}

@fragment
fn fs_support(in: SupportVertex) -> @location(0) vec4<f32> {
    return vec4<f32>(in.color, 1.0);
}
