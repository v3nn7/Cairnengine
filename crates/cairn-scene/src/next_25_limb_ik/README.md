# Limb IK

Mount the **adapter** in `crates/cairn-scene/src/skeleton.rs`. It imports the
standalone solver in `mod.rs` and reuses the compiled rig's private node tables.

```rust
#[path = "next_25_limb_ik/skin.rs"]
pub mod next_25_limb_ik;
```

Optionally re-export `pub use skeleton::next_25_limb_ik;` in `lib.rs`.
Bind once per rig with `rig.bind_limb([upper_id, middle_id, tip_id])?`.
These are rig node IDs in ancestor order. Helpers may occur between them.
Build a `LimbGoal { limb: &leg, target, limits }` per active chain.

## Sampler hook

Keep `sample_at(time)` forwarding with empty overlays and goals. When combining
with #26, forward `sample_layered_at(time, layers)` with empty goals too.
Move the existing sampling body into the common method with an additional
`goals: &[next_25_limb_ik::LimbGoal<'_>]` argument. Insert one call **after**
the complete parent-first traversal, **before** the existing mesh inverse.

```rust
self.apply_limb_goals(goals)?;
let mesh = self.globals[self.rig.mesh];
```

Sample #24 and compose #26 in local space first. Apply goals in slice order.
Overlapping chains see earlier corrections. Abort on error and publish only a
successful palette. Each new sample starts from fresh animation globals.

Use rig space throughout. Convert world contacts and poles into rig space
before solving. `LimbTarget::contact` aligns a chosen local axis to a surface
normal and offsets the joint along that normal. A missing rotation inherits
the lower bone. Weights are independent in [0, 1]. Zero position weight skips
bending. Limits are radians in [0, pi], with zero flexion at full extension.
The three joint frames require positive uniform scale and nonzero bone lengths.

## Optional compute application

For a GPU-resident global buffer, call `limb.binding().solve(...)` on the same
pose and use `APPLY_LIMB_WGSL` instead of CPU application. Group 0 binds
`regions()` as read-only u32 storage (0), `solution.corrections` as three
column-major mat4 uniforms totaling 192 bytes (1), and node globals as
read/write mat4 storage (2). Bind populated ranges. Dispatch `apply_limb`
with `(ceil(node_count / 64), 1, 1)` per chain before building the palette.
Overlapping chains require updated inputs for the next solve.
