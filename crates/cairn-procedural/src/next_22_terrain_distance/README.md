# Distant terrain integration

Expose `pub mod next_22_terrain_distance;` in `cairn-procedural/src/lib.rs` during central integration. No dependency or save-format changes. Keep one `TerrainDistance::new(1024)` per view across frames. Capacity counts 324-byte height grids.

```rust
use cairn_procedural::next_22_terrain_distance as far;
use cairn_render::gpu_culling::Aabb;

let near = terrain.tick(focus, horizontal, vertical, stream_budget, cook_budget)?;
let view = far::View { focus, editable_radius: horizontal, radius: 128, anchor };
let distant = stream.tick(&terrain, view, 8, |b| {
    frustum.intersects_aabb(&Aabb::from_min_max(b.min.into(), b.max.into()))
})?;
let instances: Vec<_> = distant.draws.iter().map(|d| d.instance(anchor)).collect();
```

Use the same signed chunk focus, horizontal radius and floating origin (cells) as the near path. The frustum and view-projection must be anchor-relative. Pass `|_| true` for all directions. Apply near changes and the new distant draw list in the same frame, even at zero budget. The near square and every still-cooked XZ column are reserved across all Y levels. Only `TerrainRuntime` owns voxel edits and collisions. Distant heights approximate the unedited revision-1 surface, with skirts to Y = -17.

The inclusive square radius is in chunks. At or below the editable radius the draw list is empty. Visible leaves are admitted by squared distance to the nearest column, then level and XZ. `overflow` counts omitted leaves beyond capacity. The example budgets eight new grids per tick. `pending` counts admitted misses, which may use a clipped cached ancestor or immediate children until ready. Cold misses without cached coverage remain empty until serviced.

## GPU contract

- Use `far::SHADER`, `vs_distance` and `fs_distance`. Triangle list, CCW, back-face culling, scene depth test/write, linear color output.
- Group 0 binding 0 is a 96-byte uniform. Supply a column-major view-projection matrix followed by two vec4s containing normalized direction toward the sun with `anchor[1] as f32` in W, and linear RGBA (e.g. `voxel_glb::terrain_color(voxel_terrain::GRASS)`).
- Group 0 binding 1 is vertex-readable storage with COPY_DST, `capacity * far::SAMPLES * 4` bytes. Write each `uploads` entry's `&heights[..]` as i32s at `byte_offset()` before drawing. Submit deltas in order. Replay `stream.resident()` if uploads were dropped or storage was recreated.
- Replace all instances every tick. Locations 0 and 1 are Float32x4 at offsets 0 and 16, instance stride 32. Draw `0..far::VERTICES` and `0..instances.len() as u32` without indices. Allow up to four instances per admitted leaf during coarsening. Skip empty draws.
