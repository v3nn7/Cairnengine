# Temporal AA for Cairn's forward pass

This module is ready for central wiring. It uses the existing `taa::TaaConfig`, Halton jitter, mesh layouts, `DepthTexture` and `experimental_postfx::SCENE_FORMAT`. It adds no dependencies or shader bindings to the main pass.

## Runtime contract

1. Declare `pub mod next_08_temporal_aa;` in `cairn-render/src/lib.rs`. Keep one `TemporalAa::new(device, crate::taa::TaaConfig::default())` per persistent view. Recreate on device change. Call `reset()` on camera cuts, scene or mesh replacement, skipped submissions and bypass. Size and projection changes reset automatically.
2. In `SceneRenderer::render_to_view_with_mode`, carry `entity.id` alongside each `InstanceRaw` through grouping. Append each ID to `packed_ids` exactly when appending its instance to `instances`, including every glTF part. Skip both for missing meshes. Use stable entity IDs, never draw indices.
3. Begin the frame after `ensure_mesh` and the transport update, immediately before the existing camera upload. This lets `Frame` borrow just the temporal field. Use the untouched camera for debug modes, single-shot exports and editor-grid views unless the grid has its own stable camera binding.

```rust,ignore
use crate::next_08_temporal_aa::{MotionDraw, RigidScene};
let frame = if temporal_enabled && !self.show_grid && shading_mode == ShadingMode::Shaded {
    self.temporal.begin(device, width, height, camera.view_matrix(), camera.projection_matrix(aspect))
} else {
    self.temporal.reset();
    None
};
if let Some(f) = &frame { f.apply_camera(&mut cam_uniform); }
queue.write_buffer(&self.camera_buffer, 0, bytemuck::bytes_of(&cam_uniform));
// Existing instance packing, contact and shadow passes. Keep light VP unchanged.

if frame.is_some() { settings.aa = 0.0; } // retain filmic exposure
let scene_view = self.post_fx.prepare(device, width, height, settings);
let opaque_view = frame.as_ref().map_or(scene_view, |f| f.scene_view());
// Render sky and opaque meshes to opaque_view. End that pass before resolve.
if let Some(f) = frame {
    let draws: Vec<_> = prepared.iter().map(|d| MotionDraw {
        vertices: &d.vertices, indices: &d.indices, format: d.format,
        range: d.range.clone(), instances: d.start..d.start + d.count,
    }).collect();
    f.resolve(encoder, scene_view, depth_view, Some(RigidScene {
        instance_buffer: &instance_buffer, instances: &instances,
        ids: &packed_ids, draws: &draws,
    }));
}
// Existing water pass on scene_view, then self.post_fx.encode, grid and UI.
```

Use mutable `settings`. Supply matching single-sample full-size views with stored linear HDR color and sampleable `Depth32Float` cleared to 1. Resolve exactly once before water and submit in order. Passing `None` for geometry supports a static world with a moving camera. Rigid motion needs the same triangle list, winding, vertex positions and transforms as the opaque pass. Skinned or procedurally displaced surfaces need their own previous positions. Water and overlays stay outside history.

## Behavior and verification

Two RGBA16F histories pack RGB and positive linear eye depth. Sky uses −1. A separate RGBA16F motion pass runs on instance changes with read-only equal depth. Camera motion otherwise comes from depth, with translation removed for the perspective sky. Motion points from current to previous stable pixel centers. Reprojection tests each bilinear tap against predicted previous depth within 1% or 0.002 world units, whichever is larger. Only a stationary view and unchanged instances permit silhouette coverage across two depths visible in both frames. A 3×3 YCoCg variance clip precedes motion-weighted blending. Four extra RGBA16F views cost 32 bytes/pixel, about 63.3 MiB at 1080p.

The opt-in `tests::headless_temporal_aa` reads back actual GPU results through PostFx and includes a rasterized silhouette. Run the module's tests with `--include-ignored --test-threads=1` on a GPU during central verification. The adjacent PNG compares a standalone 1,120-instance test bridge without AA (left) and after 32 TAA frames (right), with 3× detail below. Both use the same filmic pass with spatial AA disabled.
