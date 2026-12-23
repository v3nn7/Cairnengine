# Streamed diffuse probes

Register `pub mod experimental_transport;` and `pub mod next_06_probe_stream;` in
`crates/cairn-render/src/lib.rs`. This variant pages the existing `Grid::update` results
by `cairn_scene::world_streaming::ChunkCoord`. Share one transport `Baker` and one
world-space `Scene` snapshot (e.g. `TriangleScene`) across pages.

## Forward integration

```rust
use crate::{experimental_transport as transport, next_06_probe_stream::{Config, ProbeStream}};

let limits = device.limits();
let cap = limits.max_buffer_size.min(u64::from(limits.max_storage_buffer_binding_size));
let cfg = Config { radius: 1, side: 8, layers: 4, first_y: -1.0, warm_pages: 3 };
let mut stream = ProbeStream::new(cfg, &world, cap)?;
let extension = stream.wgsl().map_err(anyhow::Error::msg)?;
let layout = stream.layout_entry();
let buffer = stream.create_buffer(device)?;
let binding = wgpu::BindGroupEntry {
    binding: transport::BINDING,
    resource: buffer.as_entire_binding(),
};
```

Append only `extension` for the diffuse path. It specializes the storage declaration
and one index expression in `transport::WGSL` in memory. Use the returned layout
and binding in group 1, binding 2. Keep the ordinary ambient variant for devices
without fragment storage or on setup error. Changing the radius requires rebuilding
the shader and layout. Recreate the stream and buffer on geometry configuration
changes. After device loss, `create_buffer` resets uploads and keeps CPU captures.

After the existing `world.update(eye)`, sync on first use, center, load state or
revision changes (also after `force_unload_all`). Run bake and upload each frame.

```rust
stream.sync(&world, lighting_revision, |c| ready_revisions.get(&c).copied())?;
let captured = stream.bake(2, &baker, &snapshot)?;
let transfer = stream.upload(queue, &buffer, 8 * transport::PROBE_BYTES)?;
```

Return `None` for missing scene dependencies. Change the page revision for **every**
affected receiver chunk, including effects from neighboring geometry and emitters.
For unknown ray reach, world changes, sky, sun or quality edits bump the global
revision. Keep keys stable during camera motion. On sync failure the old snapshot
is retained. Use the ambient variant until sync succeeds.

Call upload before the forward draw even with a zero probe budget. The metadata
write masks stale slots and unpublished suffixes. In `fs_main`, pass the existing
ambient without AO as fallback, then apply AO once and keep the original lit sum.

```wgsl
let fallback = compute_shadow_ambient(camera.ambient_color.rgb, sky_fill, shadow, ndotl, hemi, 1.0);
let ambient = transport_diffuse(in.world_pos, geo_n, n, fallback) * mat_ao * contact_ao;
```

## Bounds

For width W = 2 × radius + 1, each page holds side² × layers records at spacing
chunk_size / side with a half-step XZ inset. GPU storage is W² pages plus the
32-byte transport header and W² pairs (physical base, published count) padded to
16 bytes. CPU storage is at most W² + warm_pages grids. The example uses 811,120
GPU bytes including 112 bytes of metadata. No page migration is needed on overlap.
`progress()` reports pending captures, queued records and published records.

The test filter `next_06_probe_stream` covers CPU behavior and Naga validation.
Add `--include-ignored --test-threads=1` for the numerical headless GPU test.
