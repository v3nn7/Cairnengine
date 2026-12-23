# Terrain collision integration

Expose `pub mod next_17_chunk_collision;` from `cairn-dynamics/src/lib.rs` during central integration. Construct one adapter per `TerrainRuntime` in the host that owns physics and procedural meshes. The two accessors avoid another engine dylib dependency in dynamics.

```rust
use cairn_dynamics::next_17_chunk_collision::{ChunkCollision, ChunkInfo, CollisionBudget};
use cairn_procedural::{voxel_chunk::CHUNK_SIZE, voxel_runtime::ChunkPayload};

let mut collision = ChunkCollision::new(
    CHUNK_SIZE as u8,
    |p: &ChunkPayload| ChunkInfo {
        coord: p.coord, origin: p.origin, version: p.version, boxes: p.colliders.len(),
    },
    |p, i| (p.colliders[i].min, p.colliders[i].max),
);
```

1. Feed each `TerrainFrame` once in tick order. Versions are global to this runtime. Removals have no serial, so never replay them. Call `collision.reset()` and discard old mesh jobs on world restore.
2. Stage uploads by `(coord, version)`. At the exclusive frame boundary, run the update below. The host supplies the readiness predicate and mesh publication code. Headless hosts can use `|_| true`.
3. Apply the returned deltas before drawing or simulating. Call `collision.step` in place of `physics.step`, inside the existing controlled-player kinematic guard.

```rust
let budget = CollisionBudget { chunks: 4, boxes: 256, retire: 256 };
let delta = collision.update(&frame.removed, &frame.replaced, budget, |p| {
    p.surface.indices.is_empty() || mesh_ready(p.coord, p.version)
});
publish_mesh_delta(&delta);
collision.step(&mut physics, scene, anchor, dt);
```

- `removed` wins over all input for that coordinate. Clear mesh and collision immediately. Empty `colliders` also clear immediately via `replaced`, even at zero budget. A buried solid may have zero indices.
- Bind only `delta.replaced` using its original payloads. Clear the draw when indices are empty. Keep the previous pair while pending or rejected. Release `retired` live versions and discard `cancelled` or `rejected` uploads by version, respecting GPU fences. Publication must be infallible after readiness succeeds.
- Continue with empty slices between ticks. Positive chunk and box budgets advance pending work. Detached entities never collide and can be reused or freed by `retire` or `collect(limit)`. Limits count adapter work. Each solver step still processes all active boxes.
- Use the same integer cell `anchor` as rendering, one unit per cell. Rebase authored positions and `ground_y` in the host. Proxies exist only during the solver step. Separate character-controller and scene queries stay unchanged.

`tests.rs` runs with dynamics after registration. `terrain_smoke.rs` is a separate `rustc --test` root linking cached `cairn_dynamics`, `cairn_scene`, `cairn_procedural` and `glam` rlibs.
