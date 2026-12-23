# GPU skinning integration

Expose `pub mod next_23_gpu_skin;` from `cairn-render/src/lib.rs` during central integration. Create one `SkinPipeline::new(device)?` per device. Its compute bind group is independent of the render layouts.

## Load once per mesh node

Supply the same JSON and resolved buffers used by `cairn_scene::gltf_rig`. For GLB these are the JSON and BIN payloads. Keep vertices in mesh space. The static importer bakes transforms and may split vertices.

```rust
let data = decode_skin_geometry(json, buffers, mesh_node)?;
let (rig, clip) = cairn_scene::gltf_rig::decode_gltf_skin(
    json, buffers, data.skin_id, mesh_node, animation,
)?;
let mesh = pipeline.upload(&rig, &data.mesh.vertices, &data.influences)?;
let mut instance = mesh.instantiate();
let mut sampler = rig.bind_clip(&clip)?;
```

For scene entity IDs use `decode_gltf_skin_for_scene` with the same node and skin plus the ID map. Share the immutable `SkinMesh` across instances. Keep a sampler and a `SkinInstance` per independent pose. Upload `data.mesh.indices` as Uint32 once. Use each draw range's `first_index..first_index + index_count`, base vertex 0 and corresponding `material_index`.

## Before shadow and forward passes

```rust
let output = instance.encode(queue, encoder, sampler.sample_at(seconds)?)?;
```

Use the scene playback time in seconds. Encode once per pose per queue submission. Queue writes precede all submitted passes. Group draws by mesh and pose. In `PreparedDraw` use `output.vertices.clone()` for slot 0 in both passes and `output.uv.clone()` for slot 2 in the forward pass. Both strides are 24 bytes. Keep slot 1 and apply the mesh node's world transform once. Use conservative animated bounds for culling.

The compute group binds the column-major mesh-local palette, immutable vertices, positions/normals and UVs/tangents at bindings 0–3 respectively. Only the palette is uploaded per frame. Zero weights preserve the bind pose. Cancelling normals fall back to the bind normal.

Dense triangles support one four-lane JOINTS_0/WEIGHTS_0 set and up to `skinning::MAX_BONES` joints. The decoder uses base geometry for morph targets. Sparse accessors, required extensions and extra influence sets return errors. Device storage and dispatch limits are checked before upload.

The test filter is `next_23_gpu_skin::`. Include ignored tests on a wgpu host to exercise compute and readback against `skin_vertex_lbs`.
