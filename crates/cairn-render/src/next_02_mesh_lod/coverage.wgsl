// One stable 16 x 16 ordered mask for all meshes of the same instance.
// Rank is computed in framebuffer coordinates, independent of geometry and time.
fn cairn_lod_keep(pixel: vec2<f32>, interval: vec2<u32>) -> bool {
    if (interval.x == 0u && interval.y == 256u) {
        return true;
    }
    let p = vec2<u32>(pixel);
    var rank = 0u;
    for (var bit = 0u; bit < 4u; bit += 1u) {
        let x = (p.x >> bit) & 1u;
        let y = (p.y >> bit) & 1u;
        rank = (rank << 2u) | ((x ^ y) << 1u) | y;
    }
    return rank >= interval.x && rank < interval.y;
}
