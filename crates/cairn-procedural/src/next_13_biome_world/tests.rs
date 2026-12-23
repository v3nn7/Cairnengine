use super::*;
use crate::{
    voxel_chunk::AIR_ID,
    voxel_runtime::TerrainRuntime,
    voxel_terrain::{GENERATOR_VERSION, GRASS},
    voxel_world::split_cell,
};

#[test]
fn revision_one_seeds_preserve_elevation_and_climate() {
    assert_eq!((GENERATOR_VERSION, BIOME_VERSION), (1, 1));
    // First five columns are the existing stream_world revision-one fixtures.
    for (seed, x, z, y, m, t) in [
        (0, 0, 0, -5, 255, 32),
        (1, 0, 0, 4, 205, 77),
        (10, -1, 16, 4, 177, 208),
        (42, 1_234_567, -7_676_767, 34, 255, 186),
        (12345, i32::MIN, i32::MAX, 9, 228, 130),
        (u64::MAX, i32::MAX, i32::MIN, -9, 184, 109),
        (42, 0, 0, 27, 0, 134),
        (42 | (1 << 63), 0, 0, 9, 177, 32),
    ] {
        let s = sample(seed, x, z);
        assert_eq!((s.surface_y, s.moisture, s.temperature), (y, m, t));
    }
    assert_eq!(sample(10, -1, 16).weights, [95, 46343, 0, 19097, 0, 0]);
}

#[test]
fn all_biomes_occur_and_shares_are_normalized_across_the_world() {
    let mut seen = [false; Biome::ALL.len()];
    for x in (-1024..1024).step_by(27) {
        for z in (-1024..1024).step_by(27) {
            let s = sample(42, x, z);
            seen[s.dominant() as usize] = true;
            assert_eq!(s.weights.into_iter().map(u32::from).sum::<u32>(), FULL);
            let total: f32 = Biome::ALL.into_iter().map(|b| s.weight(b)).sum();
            assert!((total - 1.0).abs() < 1e-6);
            let next = sample(42, x + 1, z);
            assert!(s.moisture.abs_diff(next.moisture) <= 14);
            assert!(s.temperature.abs_diff(next.temperature) <= 18);
        }
    }
    assert!(seen.into_iter().all(|v| v));
}

#[test]
fn transitions_mix_surface_parameters_and_each_climate_axis_matters() {
    use Biome::*;
    for (m, t, h, biome) in [
        (90, 115, 15, Grassland),
        (220, 115, 15, Forest),
        (0, 210, 15, Desert),
        (220, 115, -2, Wetland),
        (220, 25, 15, Tundra),
        (220, 115, 45, Alpine),
    ] {
        let s = classify(m, t, h);
        assert_eq!(s.dominant(), biome);
        assert_eq!(s.weight(biome), 1.0);
    }
    let mid = classify(141, 128, 15);
    assert!((mid.weight(Forest) - 0.5).abs() < 0.00001);
    assert_eq!(
        mid.parameters(),
        SurfaceParameters {
            linear_rgb: [34, 70, 20],
            roughness: 221,
            vegetation: 209,
        }
    );
    for m in 0..255 {
        let a = classify(m, 128, 15).weight(Forest);
        let b = classify(m + 1, 128, 15).weight(Forest);
        assert!((0.0..0.021).contains(&(b - a)));
    }
}

fn texel(map: &BiomeMap, layer: usize, x: usize, z: usize) -> &[u8] {
    let start = 4 * (layer * AREA + z * MAP_SIDE + x);
    &map.as_bytes()[start..start + 4]
}

#[test]
fn map_matches_world_columns_and_shader_layer_order() {
    let map = BiomeMap::for_chunk(10, [-1, 1]).unwrap();
    assert_eq!(map.as_bytes().len(), 2 * AREA * 4);
    // Local XZ (15.5, 0.5) maps to texel (16, 1) in both layers.
    assert_eq!(texel(&map, 0, 16, 1), [177, 208, 84, 216]);
    assert_eq!(texel(&map, 1, 16, 1), [11, 49, 26, 194]);
    for z in 0..MAP_SIDE {
        for x in 0..MAP_SIDE {
            let s = sample(10, x as i32 - 17, z as i32 + 15);
            let f = texel(&map, 0, x, z);
            assert_eq!(f[0..2], [s.moisture, s.temperature]);
            let y = (f32::from(f[2]) / 255.0 * 64.0 - 17.0).round() as i32;
            assert_eq!(y, s.surface_y);
            let p = s.parameters();
            assert_eq!(f[3], p.vegetation);
            let [r, g, b] = p.linear_rgb;
            assert_eq!(texel(&map, 1, x, z), [r, g, b, p.roughness]);
        }
    }
}

#[test]
fn both_samples_of_every_filtered_border_agree_across_zero() {
    let north_west = BiomeMap::for_chunk(7, [-1, -1]).unwrap();
    let east = BiomeMap::for_chunk(7, [0, -1]).unwrap();
    let south = BiomeMap::for_chunk(7, [-1, 0]).unwrap();
    for layer in 0..2 {
        for i in 0..MAP_SIDE {
            for offset in 0..2 {
                let last = CHUNK_SIZE + offset;
                assert_eq!(
                    texel(&north_west, layer, last, i),
                    texel(&east, layer, offset, i)
                );
                assert_eq!(
                    texel(&north_west, layer, i, last),
                    texel(&south, layer, i, offset)
                );
            }
        }
    }
}

#[test]
fn outermost_chunk_clamps_only_the_unrepresentable_halo() {
    let min = i32::MIN / CHUNK_SIZE as i32;
    let max = i32::MAX / CHUNK_SIZE as i32;
    assert!(BiomeMap::for_chunk(42, [min - 1, 0]).is_none());
    assert!(BiomeMap::for_chunk(42, [0, max + 1]).is_none());
    let map = BiomeMap::for_chunk(42, [min, max]).unwrap();
    for layer in 0..2 {
        for i in 0..MAP_SIDE {
            assert_eq!(texel(&map, layer, 0, i), texel(&map, layer, 1, i));
            assert_eq!(
                texel(&map, layer, i, MAP_SIDE - 1),
                texel(&map, layer, i, CHUNK_SIZE)
            );
        }
    }
}

#[test]
fn edits_and_restoring_a_streamed_save_preserve_the_overlay() {
    let mut runtime = TerrainRuntime::new(10);
    let pos = [-1, 4, 16];
    let ([cx, cy, cz], _) = split_cell(pos);
    let before = BiomeMap::for_chunk(runtime.world().seed(), [cx, cz]).unwrap();
    assert_eq!(runtime.world().voxel(pos), GRASS);
    assert!(runtime.set_voxel(pos, AIR_ID));
    let saved = serde_json::to_string(&runtime.snapshot()).unwrap();
    let mut restored =
        TerrainRuntime::from_snapshot(serde_json::from_str(&saved).unwrap()).unwrap();
    let frame = restored.tick([cx, cy, cz], 0, 0, 1, 1).unwrap();
    let [x, _, z] = frame.replaced[0].coord;
    let after = BiomeMap::for_chunk(restored.world().seed(), [x, z]).unwrap();
    assert_eq!(before, after);
    assert_eq!(restored.world().voxel(pos), AIR_ID);
    assert_eq!(serde_json::to_string(&restored.snapshot()).unwrap(), saved);
}
