# Editable voxel structures

Expose `pub mod next_18_voxel_structure;` in `cairn-procedural/src/lib.rs` during central integration. The module uses existing dependencies.

## Runtime

- Save one trusted `Structure` per object ID alongside terrain and palette. Equal material IDs cannot prove ownership. Edit a clone via `set(pose.local(picked_cell)?, id)`. `AIR_ID` erases one voxel.
- Use `Pose::snap(absolute_point, yaw_radians)?` for the containing cell and nearest Y quarter turn, or `Pose::on_face(hit, face, yaw)?` for adjacent placement. The pivot is the local origin cell centre. `footprint()?` returns exact cells, chunks and lowest Y per XZ column. `Footing::Base` checks the lowest layer, `EveryColumn` every column bottom, `Free` allows suspension.
- Pass the old and new pieces as `Option<&Structure>`. Use `None` on the old side to place, on the new side to remove. `preview(rt.world(), old, new, footing)?` reports collisions and missing contacts.
- **Direct writes** use `apply(&mut rt, old, new, footing)?`, which validates all cells before writing. **Journaled writes** use only `preview(journal.runtime().world(), old, new, footing)?.into_changes()?` followed by `journal.commit(revision, &changes.after)?` against the revision captured before preview. Replan on conflict. Update object metadata after success, even when the batch is empty.
- Feed `changes.after.iter().map(|e| e.position)` and the resulting world to `graph.after_edits`. `changes.before` aligns with `after` for undo. `changes.chunks` includes unloaded writes. Continue normal `tick` budgets for neighbour recooks and paired mesh/collider updates. Chunks can refresh on separate frames.

## Optional ghost pass

Use `PREVIEW_WGSL` entries `vs_structure` and `fs_structure`. Bind an origin-relative view-projection matrix at group 0 binding 0 (64 bytes). Upload `preview_cube()` once as a CCW triangle list, Float32x3 at location 0 and Float32x2 at location 1 (offset 12, stride 20). Bind `preview.instances(origin)?` as Sint32x4 at location 2 (instance step, stride 16). Draw 36 vertices per instance, straight alpha, back-face culling, no depth writes. Green indicates free cells, red collisions, amber missing contact. Keep the origin near the placement.

## Verification

The crate runs `tests.rs` once exposed. Standalone `check.rs` uses live terrain sources and validates WGSL. Compile with `rustc --edition=2024 --test check.rs` plus cached `glam`, `serde`, `serde_json` and `naga` externs (WGSL input enabled). Set `CAIRN_GATE_GLB` to a new path for the eight-chunk gate export.
