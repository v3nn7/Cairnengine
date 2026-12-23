# Scene GPU culling

Declare `pub mod next_01_gpu_cull;` in `cairn-render/src/lib.rs`. Keep the existing direct path as fallback. This module uses the current `mesh::InstanceRaw`, `gpu_culling::Frustum` and vertex slot 1. It needs no new device features or scene shader changes.

1. Pass `adapter.get_downlevel_capabilities().flags` from the owning GPU context to the renderer. For adapters supporting compute and indirect execution, add `STORAGE` to the existing `VERTEX | COPY_DST` usage at **both** instance buffer allocations. Cache `GpuCull::new(device, flags, &self.instance_buffer, MAX_DRAWS).ok()` and recreate it whenever that buffer is replaced. Keep unsupported devices on the direct path.
2. Add `local_bounds: Option<Aabb>` to the renderer's `PreparedDraw`. Use `mesh.bounds.map(|(lo, hi)| Aabb::from_min_max(lo, hi))` per glTF part and `Some(Aabb::new(Vec3::ZERO, Vec3::splat(0.5)))` for cubes. Supply finite affine transforms and bounds enclosing all deformation. Missing or non-finite bounds keep the whole batch.
3. In `render_to_view_with_mode`, after uploading the instances and before opening the main scene pass, record once with the same device, queue and encoder. The nonempty instance ranges must partition the uploaded prefix in order. The caller owns index and vertex buffer validity.

```rust
use crate::gpu_culling::Frustum;
use crate::next_01_gpu_cull::Draw;

let frustum = Frustum::from_view_proj(glam::Mat4::from_cols_array_2d(&cam_uniform.view_proj));
let culled = self.gpu_cull.as_mut().and_then(|c| {
    c.record(queue, encoder, &frustum, instances.len(), prepared.iter().map(|d| Draw {
        instances: d.start..d.start + d.count,
        indices: d.range.clone(),
        base_vertex: 0,
        local_bounds: d.local_bounds,
    })).ok()
});
```

4. Preserve the original source buffer binding, per-part material, vertex, UV and index bindings. In the **main scene pass** enumerate `prepared.iter().enumerate()` and replace just the indexed call.

```rust
if let Some(frame) = &culled {
    frame.draw_indexed(&mut pass, ordinal);
} else {
    pass.draw_indexed(draw.range.clone(), 0, draw.start..draw.start + draw.count);
}
```

Leave contact geometry and sun shadows on the original unculled stream. Off-camera casters can cast visible shadows. Submit before rewriting source or culler metadata. Concurrent views in one submission require separate source buffers and cullers.

## Guarantees and cost

- One ordered 20-byte indexed command per draw. A per-draw vertex slice keeps `first_instance = 0`. A mask and exclusive prefix preserve input order. Hidden slots in each active range become zero. Capacity beyond the active prefix is never drawn. Plane tests use a small conservative floating-point tolerance.
- The source capacity is capped at 262,144 instances and the draw budget at 8,192. Oversized or invalid input returns an error before any queue writes or dispatch. Empty input records no work.
- For D draws and T = sum of ceil(instances per draw / 64), one compute pass records three dispatches with T, ceil(D / 64) and T workgroups. Upload is 112 + 48D + 16T bytes beyond the existing instance upload. Extra GPU buffers use at most 24.72 MiB. No CPU readback or wait occurs on the runtime path.
- The CPU and Naga tests run normally. The opt-in native test `headless_matches_cpu_and_resets_every_active_slot` compares the GPU output and each indirect command with the CPU reference across reused buffers. A second native test issues three indexed indirect draws to a single pixel and checks its color. Run both with the test filter `next_01_gpu_cull` and `--include-ignored`.
