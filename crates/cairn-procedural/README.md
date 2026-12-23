# cairn-procedural · streamed voxel terrain

This crate exposes a renderer-independent, deterministic editable world. The dense working set uses the existing 16³ `VoxelChunk` and neighbour-aware face mesher; a save is the generator revision, seed and only the cells that differ from that seed. No scene, GPU or new dependency is required.

From the workspace:

```sh
cargo run --locked -p cairn-procedural --example stream_voxels
cargo test --locked -p cairn-procedural
```

The example streams 27 chunks in steps of three, digs the surface at a negative coordinate, moves out of range, then restores the edit into a new world from JSON.

```rust
use cairn_procedural::{
    voxel_chunk::AIR_ID,
    voxel_world::{VoxelWorld, split_cell},
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
let mut world = VoxelWorld::new(42);
let player_cell = [-1, 21, 17]; // integer world cell, Y is vertical
let (focus, _) = split_cell(player_cell);
let step = world.stream_to(focus, 2, 1, 3)?;
// Drop external meshes/colliders for every coordinate in step.unloaded.
// Call stream_to again on the next tick until step.remaining reaches zero.
world.set_voxel([-1, 15, 17], AIR_ID);
for chunk in world.take_dirty(2) {
    if let Some(local_faces) = world.mesh(chunk) {
        // Upload/replace only this mesh; translate by chunk * 16 at render time.
    }
}
let save = serde_json::to_string(&world.snapshot())?;
let loaded = VoxelWorld::from_snapshot(serde_json::from_str(&save)?)?;
Ok(())
}
```

**Contract.** `stream_to` takes chunk coordinates, horizontal/vertical radii in chunks (max 8/2), and a combined load+unload count, not a millisecond target. A stationary focus reuses its plan; teleporting discards stale requests. Chunk loads are nearest-first, with an explicit XYZ tiebreaker. Edits also work outside residency. Changes crossing air/solid boundaries mark adjacent resident meshes dirty at shared faces. If a custom material ID is stored, persist and restore its game-specific palette separately (built-in 0 air, 1 stone, 2 soil, 3 grass). All positions use signed 32-bit world cells; negative chunk mapping uses Euclidean division. Unsupported generator revisions and duplicate save edits are rejected.

**Scope.** This is a synchronous CPU core. It does not start editor systems, upload GPU geometry, create physics colliders, schedule background threads or write player saves to disk. The host chooses chunk and mesh budgets separately and owns the save file lifecycle.
## Coordinated runtime in Cairn Player

See [streamed world simulation](src/world_simulation/README.md) for the standalone executable, real voxel collision and navigation, persisted edits, structures, biome-aware prefab streaming and the bounded shallow-water solver. The lower-level API below is still available.

## Render and collision integration

Use `voxel_runtime::TerrainRuntime` as the owner of the editable world. Each call to `tick(focus_chunk, horizontal_radius, vertical_radius, stream_budget, cook_budget)` returns only what changed. Replace both host handles for a coordinate when applying `replaced`; drop both on `removed`. A payload with no indices clears the previous mesh. The update is atomic per chunk, not across the whole window. A zero cook budget defers updates: gameplay queries can see an edit before cached physics or graphics.

* Geometry is a right-handed Y-up indexed triangle list. Bind each contiguous `surface.draws` range to its voxel palette material. Vertices are chunk-local and UVs repeat once per voxel. Apply `origin` after subtracting the host's floating origin. The mesher joins coplanar faces with the same material and skips faces against solid resident neighbors.
* The same payload supplies disjoint, material-independent solid boxes in chunk-local coordinates (`center()` and full `size()`). These describe exact occupied volume; they are not a physics solver. The host owns GPU buffers and physics handles.
* Persist `snapshot()`, not the derived buffers. Restore with `from_snapshot()`. The `version` in a payload is a runtime update serial, not a save format version.

To see the same meshes in an existing scene, export binary glTF (choose a **new file** in an existing directory):

```sh
cargo run --locked -p cairn-procedural --example voxel_runtime -- terrain.glb
```

The example edits a trench across a chunk boundary, cooks only the dirty chunks and writes standard GLB meshes with stone, soil and grass materials. A second optional output path receives the unedited baseline GLB for before/after comparison at the same camera. The asset contains surfaces, not colliders; the colliders are exposed by the runtime API. Import the generated file as a mesh in Cairn; a GLB is a snapshot, not an interactive world or an editor terrain tool.
