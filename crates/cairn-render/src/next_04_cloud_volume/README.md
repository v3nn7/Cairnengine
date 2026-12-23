# Volumetric cloud pass

Register `pub mod next_04_cloud_volume;` in cairn-render during central integration.
Import `CloudFrame`, `CloudQuality` and `CloudVolumePass` from that module.
Keep one `clouds: Option<CloudVolumePass>` initialized to `None` per camera
buffer. Use the existing `crate::cloud_layer::CloudLayerParams` for `layer`.
Pass simulation time in seconds as `f64` so a paused view stays still.

In `SceneRenderer`, insert this after the opaque `drop(pass)`, before the
water snapshot and `self.post_fx.encode`. Leave sky and atmosphere unchanged.

```rust
if shading_mode == ShadingMode::Shaded
    && let Some(frame) = CloudFrame::new(&layer, quality, seconds)
{
    let pass = self.clouds.get_or_insert_with(|| {
        CloudVolumePass::new(device, encoder, &self.camera_buffer)
    });
    pass.record(device, queue, encoder, scene_view, depth_view, &frame);
}
```

- Use single-sampled, same-size views. The scene is linear HDR
  (`experimental_postfx::SCENE_FORMAT`), depth is sampleable `Depth32Float`,
  forward Z, cleared to 1 and stored. The pass preserves alpha and depth.
  It blends premultiplied cloud radiance over existing color without reading
  the color texture. Skip debug modes and any extra sky or tone map.
- `new` records a one-time 64³ RGBA8 noise bake (1 MiB). Submit its encoder.
  Recreate on device or camera buffer replacement. A changed depth view
  rebinds automatically. Record once per instance per queue submission.
- `Off` or an empty layer skips drawing. View / light step limits are
  Low 20 / 2, Medium 36 / 4 (default), High 64 / 6 and Ultra 96 / 8.
  World units are metres, +Y is up, wind is XZ. The range fades to 60 km.
  GPU noise differs from the CPU reference. Multiple scattering is approximate.
  Self-shadows affect cloud lighting only. Low can show grain near the horizon.
- Run the module tests with the central test build. The ignored
  `next_04_cloud_volume::headless::volume_readback` test requires a wgpu adapter.
