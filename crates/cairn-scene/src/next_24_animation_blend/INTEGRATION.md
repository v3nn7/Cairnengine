# Local clip blending

Expose `pub mod next_24_animation_blend;` in `cairn-scene/src/lib.rs`. No new dependency or scene format is required.

## Play

At Play entry, create one `BlendPlayer` per actor from owned copies of named timelines and the local rest transforms. Use `asset.nodes.iter().map(|n| (n.id, n.rest))` before compiling a skeleton, or `entity_rest(&scene.entities)` with the same IDs as `decode_gltf_skin_for_scene`. Include animated helpers and mesh nodes. Tracks outside that ID set are ignored.

```rust
let mut player = BlendPlayer::new(
    &machine.current_state,
    [("idle", idle.clone()), ("walk", walk.clone())],
    entity_rest(&scene.entities),
)?;
let mut palette = vec![glam::Mat4::IDENTITY; rig.joint_count()];
```

In the pre-physics animation phase of `PlaySession::step`, run the existing `AnimatorStateMachine` once. For this actor, let the player own the union of keyed channels. Keep the original timeline path for other channels. Handle palette and state errors in a fallible update helper.

```rust
machine.tick();
player.crossfade_to(&machine.current_state, fade_seconds)?;
player.advance(dt);
player.pose().write_palette(&rig, &mut palette)?;
player.pose().timeline().apply_to_entities(&mut scene.entities);
```

The initial state uses authored time. New states start at zero and both clocks advance during a linear fade. Repeated targets are ignored. A new target interrupts from the displayed pose. Pause by skipping advancement. For scrubbing, `sample_pair(("idle", t0), ("walk", t1), weight)` returns an independent pose.

Skip the palette call for actors without skins. The current immutable `SkinSampler` API requires rebinding each new snapshot. Keep the previous palette on failure. Matrices are mesh-local, in original joint order, with inverse binds already applied.

## Optional GPU pass

Create a separate compute pipeline from `SKIN_WGSL`. Bind group 0 uses six storage buffers with exact active ranges.

| Binding | Access | Element | Bytes |
| --- | --- | --- | ---: |
| 0 | Read | Rest position and normal, 6 f32 values | 24 |
| 1 | Read | Rest UV and tangent XYZW, 6 f32 values | 24 |
| 2 | Read | 4 u32 joint indices then 4 f32 weights | 32 |
| 3 | Read | Column-major palette matrix, 16 f32 values | 64 |
| 4 | Read/write | Posed position and normal | 24 |
| 5 | Read/write | UV and posed tangent | 24 |

Use separate `STORAGE | VERTEX` outputs. Dispatch `skin_pose` with `(vertex_count.div_ceil(64), 1, 1)` before shadows and main rendering. Feed binding 4 to vertex slot 0 in both passes and binding 5 to slot 2 in the main pass. Retain the original rest streams for every dispatch.

The scene module includes `tests.rs`. Include `shader_tests.rs` separately in the renderer's Naga test target to check the shader and buffer layout.
