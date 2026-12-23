# Four terrain layers

This is an opt-in material for tagged opaque terrain draws. It does not register a module, create a mesh or modify the scene pipeline.

1. Export `pub mod next_11_terrain_layers;` from cairn-render. Append its `WGSL` once to the scene source. Keep `vs_main` and groups 0, 1 and 3. In a terrain pipeline use `layout(device)` for group 2 and `bind(device, &layout, &params, &layers, paint.as_ref())?` for its bind group. Cache by texture handles and parameters. Rebind group 3 after switching layouts. The terrain entry point must not read glTF bindings 0–6.
2. Use the following material inputs before the shared lighting code. Skip the procedural bump, architectural bevel and editor ground-plane edge fade. Keep the existing direct GGX, shadows, contact visibility, ambient, debug and resolve paths. No changes to depth or shadow coverage are needed.

```wgsl
let dx = dpdx(in.world_pos);
let dy = dpdy(in.world_pos);
let s = terrain_surface(in.world_pos, in.world_normal, dx, dy);
let geo_n = s.geo;
let n = s.geo;
let albedo = in.color * s.albedo;
let roughness = s.roughness;
let metallic = 0.0;
let mat_ao = saturate(in.pbr.z);
```

Use white instance tint for unmodified albedo. Pass a stable world position across chunks, including any origin rebase offset. For wet terrain, feed the result once into the existing `experimental_materials` rock path. The dry material has no dependency on it.

| Group 2 | Required data |
| --- | --- |
| 7 | 80-byte `TerrainParams` uniform, packed by `bind` |
| 8 | Four equal-size `Rgba8UnormSrgb` D2 array slices in Grass, Rock, Sand, Snow order. RGB is albedo, A is linear local height. Supply mip levels for distance filtering. |
| 9 | Linear repeat sampler created by `bind` |
| 10 | Optional linear `Rgba8Unorm` D2 paint grid in the same RGBA order. `bind` supplies a fallback view when disabled. |

`TerrainParams::new` takes two ordered Y ramps (sand to grass, grass to snow), rock slope start/end in degrees from horizontal, four repeat frequencies per world unit, four perceptual roughnesses and height contrast in stops. Cliffs take precedence over elevation. After optional painting each coverage is multiplied by `2^((alpha - 1) * stops)` and normalized. Equal alpha or zero stops disables relief bias. The shader blends linear RGB and squared roughness, and exposes final `s.weights` for diagnostics. Each active slice costs up to three triplanar samples.

For painting, pass four selected `LandscapeSculptorModel.layer_weights` slices to `pack_splat(width, depth, layers)`. Upload in row-major XZ order, then use `with_paint(origin_xz, cell_size, opacity)`. A zero cell keeps automatic weights. Full opacity with the editor's initial grass mask selects grass everywhere. Paint is off by default.

`tests.rs` checks CPU weights, packing and Naga composition with the scene and natural materials. The ignored `read_back_terrain_material` test requires a headless wgpu adapter. It renders a 16 × 4 target and compares automatic and painted GPU results against Rust.

[Cairn terrain preview](Cairn-terrain-layers.png) is an isolated 1280 × 800 Vulkan render on a GeForce GTX 1650. A generated 512 × 384 heightfield and four procedural 128 × 128 tiles exercise this module and the scene shader's `direct_ggx`. The fixture uses its own lighting setup, Y ramps [0.12, 1.15] and [4.9, 6.05], rock at 35–61 degrees, 2.8 stops and no paint. The main runtime still needs the integration above.
