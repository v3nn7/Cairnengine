// PoiPlacement::chunk_transform().1, per-instance Float32x4.
// Right-handed Y-up. Rotate normals with poi_rotate_y as well.
fn poi_rotate_y(v: vec3<f32>, turns: f32) -> vec3<f32> {
    switch u32(turns) {
        case 1u: { return vec3<f32>(v.z, v.y, -v.x); }
        case 2u: { return vec3<f32>(-v.x, v.y, -v.z); }
        case 3u: { return vec3<f32>(-v.z, v.y, v.x); }
        default: { return v; }
    }
}

// Supply chunk origin relative to the current floating origin, in cells.
fn poi_vertex_position(
    local: vec3<f32>, instance: vec4<f32>, chunk_origin: vec3<f32>
) -> vec3<f32> {
    return chunk_origin + instance.xyz + poi_rotate_y(local, instance.w);
}
