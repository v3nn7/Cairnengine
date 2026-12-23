# Local point and spot shadows

## Runtime contract

1. Expose `pub mod next_51_local_light_shadow;` from `cairn-render`. Append `RECEIVER_WGSL` once to the forward shader. Create one persistent `LocalShadows::new(device, atlas_config())?` per independently submitted view. Keep the existing group 1 linear `LessEqual` sampler at binding 1. Append `layout_entries()` and `shadows.entries()` to that group's layout and resources. Binding 8 is a separate Depth32Float atlas and 9 is a 1664-byte uniform. No camera ABI changes.
2. After uploading instances, before the forward pass, record the opaque casters from the renderer's prepared draws. Use an existing complete caster revision or the fallback below. Increment `asset_epoch` on in-place mesh edits and reloads. The static transport revision alone excludes moving objects.

```rust
use crate::next_51_local_light_shadow as local;

let revision = local::caster_revision(&instances, prepared.iter().map(|d|
    (&d.vertices, &d.indices, d.format, d.range.clone(), d.start, d.count)
), asset_epoch);
let lights = local::scene_lights(scene, revision);
let report = self.local_shadows.record(queue, encoder, &lights, local::Budget::default(),
    |pass, _key, _clip| {
        pass.set_vertex_buffer(1, instance_buffer.slice(..));
        for d in &prepared {
            pass.set_vertex_buffer(0, d.vertices.slice(..));
            pass.set_index_buffer(d.indices.slice(..), d.format);
            pass.draw_indexed(d.range.clone(), 0, d.start..d.start + d.count);
        }
    });
```

3. In the direct local light loop, multiply `incoming` once by `local_shadow_factor(u32(i), -to_light, geo_n, shadow_sampler)`. Keep `punctual_attenuation` and `direct_ggx` unchanged. For the cheaper secondary-light loop multiply `atten` by `local_light_cone(u32(i), -to_l)`. Do not apply a second cone or change ambient, sun, AO or GI.
4. Submit the encoder before reusing this instance. Call `invalidate()` if recording is abandoned. Recreate the instance and group 1 after replacing the device or atlas.

## Quality and limits

The first four visible non-directional entities follow CameraUniform order, including dark slots. Spot defaults use transformed local −Z and 25°/35° half angles. Override `Light` fields by ID before recording. Default emitter radius is 0.08 world units. Resolution zero keeps the cone without shadows. The depth pass assumes opaque triangles.

The 2048² atlas uses 16 MiB. Default tiles are 256² per point face and 512² per spot with a one-texel inset. The frame budget allows six tile writes and 1,048,576 interior texels. Static hits skip the depth pass. A partial cube stays unshadowed until all six faces are current. Track `Report` for starvation. In dynamic scenes supply per-face `caster_revisions` for changed geometry, including both previous and new bounds, or increase the budget. Use `_clip` for optional per-face culling.

Hard uses one bilinear comparison. Balanced uses up to 5 depth loads and 8 comparisons. High uses up to 9 and 16. The angular radius is bounded to 8 or 14 texels. Fixed light-space kernel rotation can leave fine grain on broad edges.

## Verification

After registration run the module tests and opt into the ignored headless test `cube_and_spot_contact_filter_and_partial_clear` on a GPU. The separate WebGPU fixture used Rust-planned matrices, both WGSL stages, and the renderer's attenuation and GGX functions. On NVIDIA Turing the median of five warmed 896×512 forward passes per light was about 0.20/0.52 ms for point and 0.20/0.46 ms for spot (Hard/High). These are quantized GPU timestamps for a five-mesh fixture with 512² tiles. Atlas refresh and full-engine costs are excluded.
