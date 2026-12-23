// Bind a two-layer RGBA8Unorm D2Array view and a linear sampler.
// Chunk vertices are cell boundaries. The first cell center is local XZ (0.5, 0.5).
fn cairn_biome_uv(maps: texture_2d_array<f32>, local_xz: vec2<f32>) -> vec2<f32> {
    return (local_xz + vec2<f32>(1.0)) / vec2<f32>(textureDimensions(maps, 0));
}

// Relative moisture, temperature, surface Y in cells, and vegetation cover.
fn cairn_biome_climate(
    maps: texture_2d_array<f32>, filtering: sampler, local_xz: vec2<f32>,
) -> vec4<f32> {
    let uv = cairn_biome_uv(maps, local_xz);
    let fields = textureSampleLevel(maps, filtering, uv, 0, 0.0);
    return vec4<f32>(fields.rg, fields.b * 64.0 - 17.0, fields.a);
}

// Linear albedo and perceptual roughness. Read only this layer for terrain shading.
// LOD 0 keeps the single-cell halo sufficient even under minification.
fn cairn_biome_surface(
    maps: texture_2d_array<f32>, filtering: sampler, local_xz: vec2<f32>,
) -> vec4<f32> {
    return textureSampleLevel(maps, filtering, cairn_biome_uv(maps, local_xz), 1, 0.0);
}
