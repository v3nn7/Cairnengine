# Static mesh LOD integration

1. Add `cairn-components.workspace = true` to `cairn-render` dependencies and
   `pub mod next_02_mesh_lod;` to its crate root. This reuses `LodGroupComponent`
   for hysteresis and transition timing.
2. Cook static triangle lists once per asset version, preferably on the
   import worker. Use `IndexLods::cook(&mesh)?.upload(device)?` in place of
   the glTF index upload. Cache the resulting buffer and `LodRanges` beside
   the original `mesh.bounds()`, vertices, UVs, tangents and part bindings.
   On failure retain the validated single-LOD path. Leave u16 cubes unchanged.
3. Keep one `LodView::default()` per viewport. Before grouping instances in
   `render_to_view_with_mode`, call
   `let mut frame = view.begin_frame(camera_id, camera, [width, height], dt_seconds);`
   once per displayed frame. Supply a stable camera ID and render delta from
   the caller. Call `view.reset()` before explicit cuts, teleports or scene
   replacement. Changing camera ID or projection kind resets automatically.
4. For each visible entity with bounds use
   `frame.select(entity.id, upload_id, &ranges, scene.world_matrix(entity.id), bounds)`.
   Give each mesh upload a unique ID. Use `LodChoice::FULL` for the fallback.
   Group `choice.draws()` by asset, part,
   `draw.level` and `draw.level == choice.dominant()`. Use
   `ranges.range(part_index, draw.level)` in `PreparedDraw` with Uint32,
   base vertex 0. Maintain one `draw.coverage` per final instance in the same
   order, including [0, 256] for fallback objects. For shadow and contact
   passes submit only `choice.dominant()` per instance, with no second tick.
5. In the forward pipeline add `Some(COVERAGE_LAYOUT)` after UV/tangent,
   bind its parallel instance buffer at slot 3 and append `COVERAGE_WGSL`
   once to the shader source used by both renderer and validator. Add
   `@location(10) lod_mask: vec2<u32>` to `vs_main` and pass it to
   `@location(8) @interpolate(flat) lod_mask: vec2<u32>` in VertexOutput.
   Start `fs_main` with
   `if (!cairn_lod_keep(in.clip_position.xy, in.lod_mask)) { discard; }`.
   Keep opaque depth writes. The shader test exercises this interface.

The longest projected AABB dimension uses viewport height as its unit.
Thresholds are 0.28 and 0.09. The component defaults give 0.02 hysteresis
on either side and a 0.25 s fade.
The last available level stays visible. Reduction targets half the previous
triangle count with six bounded passes per level. Locked seams, open edges,
discontinuous normals or non-manifold vertices can limit savings. Transitions
use up to two draws, briefly three when redirected to a third level.

`check.rs` is an isolated rustc test root against cached engine libraries.
`CAIRN_LOD_MODELS` accepts an optional OS path list of glTF files in that harness.
After registration, run the `next_02_mesh_lod` tests in the central build.
Include the ignored headless test on a GPU runner. Set `CAIRN_LOD_PREVIEW`
to a new PNG path for the equal-scale false-color comparison.
