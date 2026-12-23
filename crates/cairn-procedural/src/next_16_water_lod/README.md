# Shallow water LOD

Use one active grid per connected, closed XZ patch. In `cairn-procedural/src/lib.rs`
register `pub mod next_15_shallow_water;` and `pub mod next_16_water_lod;`.
The layer reuses the solver's `Cell` and adds no dependencies.

## CPU

For a direct f64 restore of both solver buffers, register this private child in
`next_15_shallow_water/mod.rs` during integration.

```rust
#[path = "../next_16_water_lod/solver_bridge.rs"]
mod water_lod_bridge;
```

```rust
use cairn_procedural::next_16_water_lod::{LodError, Step, WaterLod};

// Once per patch, after seeding the solver.
let mut lod = WaterLod::new(width, rows, spacing, water.cells().to_vec())?;
// Between completed substeps, using caller-supplied distance bands.
let step = lod.suggest(distance_m, near_m, far_m, max_level)?;
if step != Step::Hold {
    lod.sync(water.cells())?;
    match lod.transition(step) {
        Ok(()) => water.restore_grid(lod.dimensions(), lod.cells())?,
        Err(LodError::MixedWall | LodError::UnalignedExtent) => {}
        Err(e) => return Err(e.into()),
    }
}
```

Advance and query `water` only. Keep pending simulation time and recompute CFL
at the new spacing. Refine to level zero before bed or wall edits. A mixed
wall/open quartet vetoes the whole transition. Keep that patch fine until
the obstruction changes. Each coarsening requires two even dimensions.
Keep the same patch corner. If tracking the first cell centre, shift it on
both axes by `(new_spacing - old_spacing) / 2`.

For a standalone transfer use `WaterLod::new`, `sync` with the active solver
state, then `transition`. Read `dimensions()` and `cells()` after success.
A parent has four times the area and stores mean depth and discharge.
Fine history is inactive. Unchanged parents restore their children exactly.
For a changed depth the split raises or lowers the wet columns, respects dry
sills and assigns the residual to the deepest column. Changed flows use a
common velocity. Floating-point reductions can still round. This handles
whole-patch switches. Coupling simultaneous resolutions across an open
boundary would additionally require shared face fluxes.

## GPU

Use `WATER_LOD_WGSL`, entry `water_lod`, and `Dispatch::new(fine_w, fine_h, step)`.
Dispatch `workgroups` only for `Some`. Group 0 uses the following bindings.

| Binding | Value |
|---|---|
| 0 | Uniform `params` as four u32 values |
| 1 | Read-only fine state or retained fine history |
| 2 | Read-only current coarse state, may repeat binding 1 on coarsening |
| 3 | Separate writable destination, one vec4f per output cell |
| 4 | Writable atomic u32 status, cleared to zero before dispatch |

Cell buffers use the row-major `Cell::gpu_state()` layout of `advance_water`.
Commit the destination only on zero status. Bits 1, 2, 4 and 8 indicate
mixed walls, invalid state, changed terrain and invalid layout respectively.
Push the fine buffer on coarsening and pop it on refinement. Keep the
same precision and backend for a history stack.

Run `rustc --edition 2024 --test gpu_readback.rs -o water_lod_tests.exe` then
`.\water_lod_tests.exe next_16_water_lod` in this directory. The optional
bridge adds a test under `water_lod_bridge` once registered. The standalone
non-test `gpu_readback.rs` links with wgpu 30, pollster and bytemuck and
measures the volume after each dispatch in a 512 -> 256 -> solver -> 512 run.
