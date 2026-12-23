# Animation tab integration

1. In `cairn-editor/src/main.rs`, declare `mod next_44_animation_editor;` and import
   `next_44_animation_editor::{AnimationEditor, Action as AnimationAction}`.
   Replace the independent `EditorState.timeline` field and its initializer with
   `animation: AnimationEditor` and `AnimationEditor::default()`. The only saved
   clip is `Scene.play_timeline`. The first edit creates it with autoplay enabled.
2. In `build_editor_ui`, initialize `let mut animation_action = AnimationAction::None;`.
   Replace the contents of the existing Timeline tab with the following block.

```rust
if !state.is_playing {
    animation_action = state.animation.show(ctx, &state.scene, state.selected_entity_id, None);
}
```

   Pass `Some(&asset)` for a `SkeletonAsset` with matching IDs to include joint
   indices, unkeyed rig nodes and rest poses. For imported glTF use
   `decode_gltf_skin_for_scene` with the actual scene IDs. Raw glTF node indices
   must never be interpreted as unrelated entity IDs.
3. After the final UI borrow, before save/open, call `animation_action.apply(state);`
   once in that frame. This calls the existing `push_undo` only for a validated
   change and uses `undo` / `redo` for the toolbar. Keep the existing keyboard
   shortcuts. Call `self.animation.cancel_edit()` on external undo/redo.
   When leaving the Timeline tab call `state.animation.close()` to drop the preview.
   Reset the editor to default on scene replacement and entering Play.
4. Remove the old `state.timeline.advance/apply_to_scene` block. Before rendering
   the viewport, use the following local variable and pass `view_scene.as_ref()`
   to `render_to_view_with_mode` in place of `&state.scene`.

```rust
let view_scene = if state.is_playing {
    std::borrow::Cow::Borrowed(&state.scene)
} else {
    state.animation.advance(state.scene.play_timeline.as_ref(), dt);
    state.animation.preview_scene(&state.scene)
};
```

   Preview uses a temporary scene copy when enabled. Never save it. For skinning,
   bind the current clip with `skeleton.bind_clip(clip)?` and call
   `sampler.sample_at(t)?` at `state.animation.preview_time()` when present.
   Drop the borrowed sampler before editing the clip. During Play, use only
   `PlaySession::timeline_time()` and the existing Play evaluator. Supply the
   resulting mesh-local palette to the skinning pass. No new shader or dependency
   is needed.

The PNG is an isolated CPU rasterization of the RimGui draw list with the Cairn
theme, Inter font and a sample joint. It does not exercise the full GPU viewport.
