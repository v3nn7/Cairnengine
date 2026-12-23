# Scene viewport integration

Add `mod next_41_precision_gizmos;` in `main.rs` and store `gizmo_drag: Option<Drag>` on `EditorState`, initially `None`. Replace the selected transform block and its early mouse-release reset. Keep the existing outline, icons, triad and camera. Use `gizmo_drag.is_none()` for the navigation guard and `gizmo_drag.as_ref().map(Drag::axis)` for highlighting.

1. In edit-mode Scene view map Move, Rotate and Scale to `Mode::MoveWorld`, `RotateLocal` and `ScaleLocal`. Skip View. Optional local movement and world rotation use `MoveLocal` and `RotateWorld`. Build `Gizmo::new(&state.scene, sel_id, mode, axis_len)`. Skip unavailable frames and axes, including world rotations requiring shear.
2. Reuse `project` and `seg_dist` on `g.geometry(axis)` for `axis in 0..3`. Draw each shaft from `g.pivot()` to `pivot + direction * length` or each ring through `pivot + u * cos(t) + v * sin(t)`. Pick the closest projected segment inside the existing tolerance. Ignore collapsed shafts.
3. On unconsumed left press over a handle, call `g.begin(axis, ray)`. Keep the returned drag and consume the click. Use `state.camera.screen_ray(GVec2::new((mouse.x - vp_pos.x) / vw, (mouse.y - vp_pos.y) / vh), vw / vh)` for every sample, including release. Keep capture outside the viewport. Freeze camera navigation and exclusive edits during capture.
4. Call `drag.update(&mut state.scene, ray, snap)` before drawing the guide. Use `Snap::OFF` when grid snap is off, otherwise `Snap::default()` or the configured steps. World movement snaps the selected coordinate to the absolute grid. Local movement snaps travel in metres, rotation snaps relative degrees and scale snaps the multiplier delta. Invalid steps disable that channel. `drag.amount()` returns metres, unwrapped radians or multiplier delta.
5. On Escape, focus loss, a change of tool, selection, scene or play mode, or an update conflict, take the drag and call `cancel(&mut state.scene)`. Resolve capture before save, history navigation or document replacement. Report conflicts without replaying stale edits.

## Single undo snapshot

Set a local `finish_gizmo` flag on release. At the start of the deferred actions in `build_editor_ui`, after the `im_ctx` borrow ends, complete the transaction synchronously.

```rust
if finish_gizmo && let Some(drag) = state.gizmo_drag.take() {
    match drag.finish(&mut state.scene) {
        Ok(Some(edit)) => {
            state.push_undo();
            edit.apply(&mut state.scene).expect("push_undo only snapshots the scene");
        }
        Ok(None) => {}
        Err(_) => state.log(LogLevel::Warn, "Gizmo target changed during drag."),
    }
}
```

`finish` restores the starting local TRS. Only a changed gesture reaches `push_undo`, which already clears redo and marks the document dirty. Leave `action_push_undo` and `dirty` untouched during the gesture. `Edit::revert` is available for a command-based host.

## Optional ruler

Use `drag.guide` to project up to 146 world-space lines into the clipped draw list. Alternatively, use `GUIDE_WGSL` in a dedicated viewport pass with premultiplied alpha, no depth writes, no culling and triangle-list topology. Draw six vertices per `GuideLine::instance()` with two per-instance Float32x4 attributes at offsets 0 and 16, stride 32. Entry points are `vs_guide` and `fs_guide`. Group 0 binding 0 is a 96-byte uniform containing column-major view-projection, linear RGBA tint, viewport size in physical pixels and two padding floats.
