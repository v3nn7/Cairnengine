# Volumetric cloud pass

The renderer imports `CloudFrame`, `CloudQuality` and `CloudVolumePass`
from `next_04_cloud_volume`.
Keep one `clouds: Option<CloudVolumePass>` initialized to `None` per camera
buffer. Use the existing `crate::cloud_layer::CloudLayerParams` for `layer`.
Pass simulation time in seconds as `f64` so a paused view stays still.

For a standalone volume, record the pass after opaque geometry and before
the water snapshot and post-processing.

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
  Low can show grain near the horizon.
- The woodland path uploads the frame before lighting. It projects transmission
  along the sun into a 192 × 192 map with a 6 m pitch. Points project back to
  the map at y=0. When the camera lies below the inner sphere, the entry and
  exit can be in the second interval. The sky integrates along logarithmically
  spaced radii from such cameras. Clipped rays, two-interval rays and cameras
  inside the layer retain direct interval sampling as needed. The logarithmic
  sequence is anchored at 2.2 times the base altitude. This reduces radial
  sliding of the samples when the observer changes height.
- Woodland towers lean along the prevailing wind. Their bases follow a
  varying condensation level. Local billows also change how strongly the
  droplets block light. These density changes apply to projected sunlight,
  the sky and its planar reflection. The estimate for the first shadow
  segment uses local density to temper bright edges at grazing angles.
- A thin sheet at 7.9 km adds high streaks seen through gaps in the lower
  deck. It uses two samples of the existing noise texture and drifts twice
  as fast as the lower deck. Its effect fades near the horizon and as the
  viewer approaches the lower layer. It only contributes to open sky
  pixels and casts no additional shadow. The non-woodland path keeps the
  original single cloud layer.
- Woodland planar reflections reuse the same noise tile with an independent
  camera, depth view and lower step budget. Finish reflected geometry and
  store its depth before composition. The main view still uses the selected
  quality.
- For Low and Medium woodland skies, `CloudFrame::distant` bounds all
  visible geometry with a sphere. When this sphere lies inside the planet's
  inner cloud boundary, integrate one sky ray for each 2 × 2 footprint
  that includes a sky pixel. At resolve time, omit fully occluded taps
  and test the original depth at each pixel. Depth replacement invalidates
  the cached target and bindings. Other views use the original per-pixel
  path. See [Alder Vale](../../../../examples/alder-vale/README.md) for
  the editor controls and the GPU regression command.
- Run the module tests with the central test build. The ignored
  `next_04_cloud_volume::headless::volume_readback` test requires a wgpu adapter.
