# Structural support

1. Expose `pub mod next_19_structural_support;` in `cairn-procedural/src/lib.rs` during central integration. No new dependencies.
2. On world creation or restore, keep one graph alongside `TerrainRuntime`. Use `let (mut graph, initial) = SupportGraph::with_policy(runtime.world(), classify);`. The stable callback `classify([i32; 3], VoxelId) -> Role` receives solid overrides only. Allowlist construction as `Member`, fixed anchors as `Foundation`, and return `Ignore` for everything else, including any player or weapon proxies. `SupportGraph::new` treats all solid overrides as members.
3. Collect global cell positions for successful `runtime.set_voxel` calls, including terrain edits and material swaps. After the whole batch call `let report = graph.after_edits(runtime.world(), changed);`. Streaming and mesh cooking require no graph events. Rebuild on world or policy replacement.
4. `report.unsupported` lists affected components in canonical XYZ order. Filter on `lost_support` for detachments since the last batch. `members` contains current cell positions and material IDs for observation only. No removal, damage, or physics action is scheduled. Query individual members via `graph.support_at(cell)`.

A path through shared faces to any unmodified solid terrain or fixed anchor supports the entire component. All six directions count. This model assumes rigid connections without load limits. Bootstrap reads the sparse save once. Each batch samples local changes and traverses affected components synchronously, including their unloaded portions.

## Optional diagnostic pass

Use `SUPPORT_DEBUG_WGSL` as its own line-list pipeline with `vs_support` and `fs_support`. Bind the origin-relative view-projection matrix (64-byte uniform, group 0 binding 0). Upload `graph.debug_instances(origin)` as `Float32x4` at location 0, stride 16, step mode Instance. Draw `0..6` vertices per instance. Green indicates direct contact, blue indicates a connected member, and red indicates an unsupported member. Disable depth testing for a view through occupied cells.
