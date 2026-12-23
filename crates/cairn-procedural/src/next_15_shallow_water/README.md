# Shallow water integration

The integration owner adds `pub mod next_15_shallow_water;` to `cairn-procedural/src/lib.rs`.
The CPU solver uses only `std`. No renderer or Cargo changes are required to run it.

## Runtime

1. Keep one `ShallowWater` per connected simulation patch. For a `Landscape` pass
   `ShallowWater::new(land.width, land.depth, land.cell_size, &land.heights)?`.
   Local cell centres are `(x, z) * cell_size` relative to the first sample.
   For unit voxels use centres `(x + 0.5, z + 0.5)` and floor Y equal to the top
   solid voxel's Y plus one. Read edits via `TerrainRuntime::world().voxel(...)`.
   The grid has one column per XZ location and closed outer edges.
2. Start dry. Mark full-height walls with `set_solid(x, z, true)?`. Seed wet cells
   once with `set_water(x, z, depth_m, [vx, vz])?` in metres and m/s.
   Before the next physics step, apply changed elevations with `set_bed(x, z, y)?`.
   This preserves water depth and momentum. A new wall displaces water at rest
   into open neighbours or returns `NoDisplacementPath` without mutating the grid.
3. In the physics tick use `pending += f64::from(dt_seconds);` then
   `pending = water.advance(pending, 8)?.remaining_seconds;` with a per-tick budget.
   `cells()[z * width + x]` supplies `surface_y()`, `depth` and `velocity()` for
   rendering and buoyancy. Skip absent surfaces. `volume_m3()` includes thin films.
   The Gerstner surface is independent and never feeds back into the solver.

## Optional WGSL compute

`SHALLOW_WATER_WGSL` implements one equivalent first-order Rusanov substep in f32.
Use one authoritative state. Group 0 binding 0 is a 16-byte uniform
`[width: u32, rows: u32, dt_over_cell_size: f32, pad: u32]`.
Bindings 1 and 2 are separate read and read-write storage buffers, each with
`width * rows` values from `Cell::gpu_state()` in row-major order
`[h, h*vx, h*vz, bed_y]`. Depth -1 denotes a solid. Dispatch `advance_water`
with `(ceil(width/8), ceil(rows/8), 1)` groups and swap buffers after each step.
Before each dispatch bound dt by `0.24 * cell_size / max(max(abs(vx), abs(vz)) + sqrt(9.81*h))`
over wet cells of the current state. Skip dry grids. A GPU-only runtime must
supply that reduction or a conservative speed bound and handle edits on its own.

## Verification

Run `rustc --edition 2024 --test mod.rs -o water_tests.exe` and `.\water_tests.exe --nocapture`
from this directory. The excavation test lowers a bank between an isolated pond
and a dry pit, then measures inflow and total volume for six simulated seconds.
`gpu_readback.rs` is a standalone optional executable linked against the workspace's
wgpu 30, pollster and bytemuck. It compares 128 dispatches to the CPU including
a gate and a dry pit. It is outside the crate module tree.
