# Editable terrain navigation

Expose `pub mod next_31_dynamic_nav;` in `cairn-dynamics/src/lib.rs` during central integration. Keep the existing `NavGrid`, baked meshes and steering APIs. This module handles weighted, multi-level voxel paths and uses only the standard library.

## Frame order

1. Create a `DynamicNav::new(tile_limit, job_limit)` per `TerrainRuntime`. Size the first limit for the streaming window (up to 17 x 5 x 17 chunks). Drop all cached paths and GPU tickets on world reset.
2. Immediately after every `TerrainRuntime::tick`, before another edit, consume the frame in order. The adapter belongs in the crate owning both runtimes. See `smoke.rs` for a tested example.

```rust
for &p in &frame.removed {
    nav.remove(p);
}
for payload in &frame.replaced {
    let chunk = terrain.world().chunk(payload.coord).expect("resident payload");
    nav.stage(payload.coord, payload.version, chunk.as_slice())?;
}
nav.rebuild(chunk_budget);
let completed = nav.advance(turn_budget);
```

3. Stage all replacements, including empty chunks. Terrain versions increase globally from 1. Stop and handle any stage error before accepting a later version. An unchanged snapshot preserves its navigation revision. An edit becomes visible with the cooked physics payload. Pending chunks pause affected searches, unloaded space blocks traversal.
4. Submit `Request { id, start, goal, limits }` on a new destination or invalidation. Reusing an ID replaces the pending request. Cancel on despawn. Poll `ResultItem::outcome` and check `nav.is_current(&path)` after each frame before following a cached route. On invalidation stop the agent and resubmit from its current feet cell.

Coordinates are signed unit voxels in XYZ order, Y up. Each path includes both endpoints. Map feet to world points `(x + 0.5, y, z + 0.5)` and skip the start for `NavAgentComponent::set_path`. Use the movement controller for steps. Agents occupy one column, height 1..=16, rise/drop 0..=16. No radius inflation or diagonal moves.

The start costs zero. Each step costs `entry_cost(support_id) + uphill_per_voxel * positive_rise`. Use a stable pure function. ID 0 is air and an entry price of 0 forbids that solid. `max_cost` is inclusive. Each scheduler turn checks a sleeping request or performs at most one heap pop. `max_pops` includes stale entries and retries. Monitor `pending_chunks()` and `pending_paths()` for backlog.

## Optional compute pass

For one `next_upload()` ticket, dispatch `COLUMN_MASKS_WGSL` entry `column_masks` with (4, 1, 1) workgroups. Group 0 binding 0 is 8192 bytes of little-endian u16 materials in `x + 16*z + 256*y` order. Binding 1 is 256 writable u32 masks. Pass the trusted readback to `finish_upload(coord, revision, masks)` and discard rejected results. CPU `rebuild` is always available.

Run `rustc --edition=2024 --test mod.rs` for isolated tests. The separate `smoke.rs` harness uses `rustc --edition=2024 --test` with cached `--extern cairn_procedural`, `--extern naga` (WGSL input) and their dependency search paths.
