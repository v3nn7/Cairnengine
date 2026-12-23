// One non-indexed, instanced triangle list. Counter-clockwise, Y up, back-face culling.
struct Camera {
    view_proj: mat4x4<f32>,
    sun_anchor: vec4<f32>, // normalized direction to light, floating origin Y
    albedo: vec4<f32>,     // linear palette color
}
@group(0) @binding(0) var<uniform> camera: Camera;
@group(0) @binding(1) var<storage, read> heights: array<i32>;

struct Vertex {
    @builtin(position) clip: vec4<f32>,
    @location(0) position: vec3<f32>,
}

fn sample_height(slot: u32, grid: vec2<f32>) -> f32 {
    let p = vec2<u32>(grid);
    let index = slot * 81u + p.y * 9u + p.x;
    let h = f32(heights[index]);
    let f = fract(grid);
    if all(f == vec2<f32>(0.0)) {
        return h;
    }
    // A clipped ancestor may end within a grid cell. Preserve the mesh diagonal.
    let dx = select(1u, 0u, p.x == 8u);
    let dz = select(9u, 0u, p.y == 8u);
    let hx = f32(heights[index + dx]);
    let hz = f32(heights[index + dz]);
    if f.x + f.y <= 1.0 {
        return h + (hx - h) * f.x + (hz - h) * f.y;
    }
    let opposite = f32(heights[index + dx + dz]);
    return opposite + (hz - opposite) * (1.0 - f.x) + (hx - opposite) * (1.0 - f.y);
}

@vertex
fn vs_distance(
    @builtin(vertex_index) vertex: u32,
    @location(0) source: vec4<f32>,
    @location(1) window: vec4<f32>,
) -> Vertex {
    let corners = array<vec2<f32>, 6>(
        vec2<f32>(0, 0), vec2<f32>(0, 1), vec2<f32>(1, 0),
        vec2<f32>(1, 0), vec2<f32>(0, 1), vec2<f32>(1, 1)
    );
    let corner = corners[vertex % 6u];
    let quad = vertex / 6u;
    var grid = vec2<f32>(f32(quad % 8u), f32(quad / 8u)) + corner;
    // Four outward skirts close cracks where neighboring tiles have unequal edge samples.
    if quad >= 64u {
        let t = f32(quad % 8u) + corner.x;
        switch (quad - 64u) / 8u {
            case 0u: { grid = vec2<f32>(8.0 - t, 0.0); }
            case 1u: { grid = vec2<f32>(0.0, t); }
            case 2u: { grid = vec2<f32>(t, 8.0); }
            default: { grid = vec2<f32>(8.0, 8.0 - t); }
        }
    }
    grid = clamp(grid, window.xy, window.zw);
    let xz = source.xy + source.z * grid;
    let bottom = quad >= 64u && corner.y == 1.0;
    let y = select(sample_height(u32(source.w), grid), -17.0, bottom);
    var out: Vertex;
    out.position = vec3<f32>(xz.x, y - camera.sun_anchor.w, xz.y);
    out.clip = camera.view_proj * vec4<f32>(out.position, 1.0);
    return out;
}

@fragment
fn fs_distance(in: Vertex) -> @location(0) vec4<f32> {
    let n = normalize(cross(dpdy(in.position), dpdx(in.position)));
    let diffuse = max(dot(n, camera.sun_anchor.xyz), 0.0);
    return vec4<f32>(camera.albedo.rgb * (0.25 + 0.75 * diffuse), 1.0);
}
