# Streamed world runtime

From the workspace root, build the real standalone Player with its Windows DLL crates as primary targets (the direct single-package build can fail to resolve the mixed Rust library formats):

```sh
cargo build --locked --offline -j1 -p cairn-scene -p cairn-tools -p cairn-render -p cairn-procedural -p cairn-dynamics -p cairn-sound -p cairn-collab -p cairn-gameplay -p cairn-app
```

Run it without opening a window:

```powershell
.\target\debug\cairn-app.exe --world-sim crates/cairn-app/tests/fixtures/world_sim.json --simulate 180 --report-bodies
```

The config asset supplies a prefab, a capsule character, a rigid body, a route and a water region. The JSON report exposes instantiated prefab roots, body contacts, navigation status and water volume rather than treating compiled systems as running.

- Keep one `WorldSimulation` and pass it signed chunk coordinates and per-frame budgets. `WorldFrame` is a delta: near mesh/collider payloads, biome and hydrology tiles, POI instance changes and far uploads/draws. Consume added and removed items in the same update. Renderer and navigation use one owning near world; distant meshes are noncolliding approximations of the original terrain.
- One checked voxel edit updates region beds, true heights, support, POI planning and collision/navigation recooking, even for cells not yet loaded. `replace_structure` uses the caller's trusted previous placement rather than guessing ownership from material IDs. An optional voxel journal is durable. Structure identity, live water state and spawned entity state are not stored in that journal.
- Hydrology classifies the complete seed (plus sparse edited surface heights) on a single background worker. Failed catchment bounds are reported via `hydrology_errors` rather than clipped to the loaded window. Ordinary ticks do not block on a tile. `prime_water` is an optional loading-stage barrier.
- `request_water` opts into a single pinned, connected rectangular basin, one to eight chunks/axis; it has closed boundaries. One shallow-water solver owns volume as it crosses internal chunk borders. Distance LOD and edits preserve that volume, rather than reseeding the river as the camera moves. This is a heightfield simulation, not a 3D cavern fluid solver or a persisted global river network. `surface_texels` samples the one active surface, including shared halos, for a renderer requesting the latest RGBA32Float tile.
- The app's `--world-sim` path is headless. Append `--screenshot new.png` to render its actual final near terrain, prefab entities and wet SWE cells with the engine renderer. The opaque water surface is a solver diagnostic, not the production water shader. This is not a live editor viewport. For fixed scenes and audio use `--scene`. Authored actors may opt into `Scene::play_animators`; `PlaySession` then evaluates the graph before physics. Imported skins can use `sample_layered_ik_at` and `sampled_mesh_world` or the blended equivalent `BlendPose::write_layered_palette` for post-blend IK.
