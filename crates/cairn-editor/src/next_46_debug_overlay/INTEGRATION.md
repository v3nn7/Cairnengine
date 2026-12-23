# Scene viewport integration

Declare `mod next_46_debug_overlay;` in `crates/cairn-editor/src/main.rs`. Keep one
`DebugOverlay::new(8192)` and one `Layers::default()` per viewport. Default layers
are off. Drive checkboxes from `Category::ALL`, `category.legend()` (label and
linear RGBA), `layers.enabled(category)` and `layers.set(category, checked)`.
All dependencies are already in the editor manifest.

Call after `scene_renderer.render_to_view_with_mode(...)` and before RimGui samples
the offscreen view. Use the same camera, target, encoder and queue submission.

```rust
state.overlay.begin_frame(state.debug_layers);
if state.center_tab == CenterTab::Scene {
    state.overlay.colliders(&state.scene);
    // Append optional navigation and contacts here.
    if let Err(reason) = state.overlay.record(
        &state.gpu.device, &state.gpu.queue, &mut encoder,
        &state.offscreen, &state.camera,
    ) {
        log::warn!("Debug overlay skipped ({reason})");
    }
}
```

- `colliders` shows explicit physics boxes, including hidden meshes, and active
  gameplay triggers. It does not infer collision from rendered meshes.
- Pass an existing `&BakedNavMesh` to `navmesh(mesh, world_y)` and optionally
  `nav_path(mesh, &region_ids, world_y)`. Use the floor height plus a small lift.
  IDs come from `mesh.find_region_path`. The line joins region centers through
  portal midpoints. The editor currently owns no baked mesh.
- `contacts(&report.contacts, 0.5)` takes `PhysicsRuntime` contact manifolds.
  Omit it for the current `PhysicsWorld`, which exposes no contact list.

The shared budget is in lines, capped at 32,768. Earlier calls take priority.
Read `stats().lines(category)`, `invalid_shapes` and `truncated` after collection.
The pass loads existing color and tests read-only depth. Record at most once
per instance per submission. Recreate on device replacement. Resizes reuse
the buffers. No changes to the renderer, main shader or manifests are required.

The ignored test `offscreen_scene_contains_all_six_overlay_colors` needs a
headless adapter. Set `CAIRN_OVERLAY_PREVIEW` to a new PNG path to save its frame.
