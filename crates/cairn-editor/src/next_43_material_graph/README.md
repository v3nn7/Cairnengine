# Material Graph — integration

1. Declare `mod next_43_material_graph;` in the editor binary. Existing dependencies suffice. Keep an `Option<next_43_material_graph::Editor>` outside the shared inspector. Open with `Editor::new(&entity)?` for a built-in mesh with a renderer. Drop or reopen the draft when the selection, document or scene snapshot changes.
2. Call `draft.show(ctx)` inside a separate rimgui window (about 820 × 650 px). Skip editing during Play. A true return requests Apply. For the currently selected entity at index `i`, use a single scene undo snapshot before writing.

```rust
if draft.show(ctx) && draft.would_change(&state.scene.entities[i]) {
    state.push_undo();
    draft.apply_to(&mut state.scene.entities[i]);
}
```

Keep the draft borrow separate from `state` during this block. The editor's existing `push_undo` marks the scene dirty. Apply writes only linear RGB, roughness, metallic and AO. Alpha remains in the graph. The normal map and imported model materials are untouched. The renderer already consumes the baked entity fields.

3. Optional draft persistence uses `draft.graph()` and `draft.node_ids()` together with `Editor::from_graph(&entity, graph, &ids)?`. The graph uses the existing `cairn_scene::MaterialGraph` serde format. Layout is recomputed. Scene saving alone preserves the baked values.
4. For a shader variant, `draft.compiled().wgsl()` or `compile(&graph)?.wgsl()` provides one Naga-validated helper, `fn cairn_graph_eval() -> CairnGraphSurface`. Insert it once per module. The result has `albedo: vec4<f32>` and `roughness`, `metallic`, `ao` as `f32`. Revalidate the complete variant before replacing a working pipeline. This module creates no GPU bindings or entry points.

Scalar and RGBA operands may mix through broadcast. Lerp T and scalar channels require scalars. Albedo requires RGBA. The compiler checks up to 96 nodes and 32 levels of value dependencies. Only the output's ancestors are emitted. Invalid edits retain the last valid draft.
