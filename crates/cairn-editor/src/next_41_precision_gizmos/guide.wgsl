// Overlay pass, triangle-list, six vertices per GuideLine, no depth writes.
// The viewport and scissor are the Scene image. Widths are in physical pixels.
struct View {
    view_projection: mat4x4<f32>,
    tint: vec4<f32>,
    viewport_px: vec2<f32>,
    padding: vec2<f32>,
}

@group(0) @binding(0) var<uniform> view: View;

struct Vertex {
    @builtin(position) position: vec4<f32>,
    @location(0) @interpolate(linear) side_px: f32,
    @location(1) @interpolate(flat) half_width: f32,
    @location(2) @interpolate(flat) opacity: f32,
}

@vertex
fn vs_guide(@builtin(vertex_index) index: u32,
            @location(0) start_width: vec4<f32>,
            @location(1) end_opacity: vec4<f32>) -> Vertex {
    var a = view.view_projection * vec4<f32>(start_width.xyz, 1.0);
    var b = view.view_projection * vec4<f32>(end_opacity.xyz, 1.0);
    let hidden = Vertex(vec4<f32>(0.0, 0.0, -1.0, 1.0), 0.0, 0.0, 0.0);

    // Clip to the WGPU near plane before perspective division.
    if a.z < 0.0 && b.z < 0.0 { return hidden; }
    if a.z < 0.0 {
        a = mix(a, b, a.z / (a.z - b.z));
    } else if b.z < 0.0 {
        b = mix(b, a, b.z / (b.z - a.z));
    }
    if min(a.w, b.w) <= 0.000001 { return hidden; }

    let viewport = max(view.viewport_px, vec2<f32>(1.0));
    let delta = (b.xy / b.w - a.xy / a.w) * viewport;
    if dot(delta, delta) < 0.0001 { return hidden; }

    let normal = normalize(vec2<f32>(-delta.y, delta.x));
    let at_end = index == 1u || index == 4u || index == 5u;
    let positive = index == 2u || index == 3u || index == 5u;
    let point = select(a, b, at_end);
    let half_width = 0.5 * start_width.w;
    let side = select(-1.0, 1.0, positive) * (half_width + 0.5);
    let offset = normal * (2.0 * side * point.w) / viewport;
    return Vertex(vec4<f32>(point.xy + offset, point.zw), side, half_width, end_opacity.w);
}

@fragment
fn fs_guide(input: Vertex) -> @location(0) vec4<f32> {
    let coverage = clamp(input.half_width + 0.5 - abs(input.side_px), 0.0, 1.0);
    let alpha = view.tint.a * input.opacity * coverage;
    return vec4<f32>(view.tint.rgb * alpha, alpha);
}
