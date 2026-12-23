# Static voxel hydrology v1

Add `pub mod next_14_hydrology;` to the procedural crate root during central integration. The module uses only std and existing terrain APIs. Keep `check.rs` and `gpu_check.rs` outside the module tree.

## Runtime

- Create one `Hydrology::new(runtime.world().seed(), Settings::default())` per worker. On `TerrainFrame::replaced`, request `chunk([cx, cz])` once per distinct XZ. Share the result across Y and release it after the last vertical owner disappears. Solve off the render thread. A cold query traverses whole plateaus and the upstream tree.
- The default bed is `voxel_terrain::surface_height + 1`. For edits, use `Hydrology::from_bed` with an immutable full-world top-face sampler, including unloaded columns. Rebuild workers and invalidate tiles on revision changes. Cache by terrain revision, seed, `HYDROLOGY_VERSION`, stream threshold and XZ. Discard stale jobs. No change to voxel saves or solid colliders.
- `sample([x,z])` returns the terminal XZ, D4 receiver, upstream count, bed and water class. Each cell contributes one unit. Streams start at 64 cells by default. Terminal lakes fill to the lowest boundary saddle. This is a static retention model with no inter-basin transfer. `CatchmentTooLarge` means the whole search exceeded the worker limit (131,072 columns by default). Increase the limit or defer the tile. Never clamp the search to residency.
- For shallow water, initialize each interior column once with `bed_y` and `set_water(x, z, column.depth(), [0.0; 2])` at unit scale. The dynamic solver then owns its volume. Exclude halos from simulation and inventory.

## GPU

Upload `chunk.texels(origin_y)` as a single unfiltered `Rgba32Float` texture, X fastest, `TILE_EDGE × TILE_EDGE` (18 × 18 including halos). RG holds surface Y relative to the shared origin and vertical depth. BA holds unit current XZ, zero for standing or dry water. Direction has no speed units.

Append `HYDROLOGY_WGSL` to the consuming shader. Bind a nonfilterable float texture visible to consuming stages. For local XZ in `0..CHUNK_SIZE`, call `cairn_hydro_vertex(tile, cell, face, corner)` with faces 0 through 4 (+Y, −X, +X, −Z, +Z) and corners 0,1,2,0,2,3. Add chunk XZ relative to the floating origin. Use the existing water material and depth test, allowing equality where a drop covers a voxel wall. Dry and hidden faces degenerate. Use `cairn_hydro_load` for current and depth.

## Isolated checks (Rust 2024)

Run `rustc --test check.rs` with cached `cairn_procedural` and `naga` (wgsl-in). Run `rustc gpu_check.rs` with cached `cairn_procedural`, `wgpu`, `pollster` and `bytemuck`. Pass `--edition=2024`, the corresponding `--extern` paths and transitive `-L dependency` directories, then execute each binary. The PNG is a CPU diagnostic for seed 42, XZ −128 through 127.
