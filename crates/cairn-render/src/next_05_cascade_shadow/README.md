# Cascaded sun shadows

Register `pub mod next_05_cascade_shadow;` in cairn-render during integration.
Keep the single-map variant for disabled shadows or invalid inputs. No changes
to `CameraUniform`, vertex formats or the transport filter are required.

1. Reserve 1–4 square tiles in near-to-far order. The current 2048² sun map
   holds four 1024² tiles. Use `ShadowAtlas::allocate_directional_csm` and
   fetch each final `allocation.rect` after any repacking. Use the full pixel
   rectangles. The fit reserves its own guard for the 12-texel sun filter.
2. Once per view, before TAA jitter, call
   `Settings::default().prepare(camera, aspect, scene.sun_direction, atlas_size, &rects)`.
   On `None` select the fallback. Defaults use PSSM λ = 0.75, a maximum view
   depth of 120, 24 world units of caster padding and a 12% transition at the
   end of each slice. The final transition fades to unshadowed visibility.
3. Clear the sun depth texture to 1 once. For each `c` in `frame.cascades()`,
   set the viewport and scissor to `rects[c.index]`. Use the existing
   `vs_shadow` and a copy of the view's camera uniform with
   `light_view_proj = c.light_view_proj.to_cols_array_2d()`. Bind a separate
   buffer or aligned dynamic offset per draw set. Rewriting one buffer before
   submission makes all draws use the last matrix. Include off-camera casters
   and the overlap in any culling. Keep the main camera binding intact.
4. Keep group 1 bindings 0 and 1 (Depth32Float 2D and linear LessEqual).
   Binding 2 is reserved for diffuse transport. Add fragment uniform binding 3
   (`UNIFORM_BYTES` = 384, UNIFORM | COPY_DST). Upload once per view with
   `queue.write_buffer(&buffer, 0, bytemuck::cast_slice(frame.uniform()))`.
5. Append `experimental_transport::SUN_WGSL` and this module's `WGSL` once.
   Until transport is registered, its source is available from
   `include_str!("experimental_transport/sun.wgsl")` in `renderer.rs`.
   In the enabled `fs_main` variant replace the direct map/box shadow block
   preceding `let sunlight` with the line below. Reuse the existing world
   derivatives. Pass the same angular radius in radians as the sun baker.

```wgsl
let shadow = csm_shadow(in.world_pos, cross(dx, dy), 0.00465);
```

The fragment stage takes one filtered visibility sample outside transitions
and at most two inside. The atlas transform preserves the filter's physical
texel scale. If its tap radius changes, update `FILTER_GUARD` and the coverage
tests. The public `Frame::blend` accepts positive linear view depth for debug
overlays. Run the `next_05_cascade_shadow` test filter after registration.
