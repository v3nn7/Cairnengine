# Material texture streaming

## Runtime contract

1. Declare `pub mod next_03_texture_budget;` in the render crate. Own one `TextureBudget` and a `HashMap<TextureId, GpuTail>` table in `SceneRenderer`. In `ensure_mesh` / `gltf_textures::Materials::upload`, allocate IDs per asset generation, image index and sRGB flag. Register each once. Keep the existing sampler and mip-filter rules. Supply mip data from a retained source or asset worker and skip eager upload for streamed maps. Preserve glTF's linear-light filtering of sRGB color.
2. Call `begin_frame(limits)` once, then `request(id, mip, priority)` for visible maps or prefetch. Mip 0 is finest. Larger priority wins. Same-frame requests merge. Call `release(id)` when demand ends. Optional `pin(id, Some(k))` requests and protects levels k through the coarsest. The queue drops surplus detail first, then uses priority and least recent use. Equal ranks retain existing data.
3. Drain `next_transfer()` until `None`. Fetch only `load_mip()` when present. On the render thread check `is_pending(job)`, then call `GpuTail::encode_rgba8(device, queue, encoder, job, old, srgb, bytes)`. Use empty bytes for evictions. Submit the encoder. Swap views and rebuild affected `GpuMesh.bindings` at a frame boundary. For a missing tail bind the existing dummy with its map flag cleared. Implicit `textureSample` works unchanged.
4. Call `finish(job, true)` once the old bindings and GPU storage are retired. On failure or cancellation retain the old view, retire any new allocation and call `finish(job, false)`. In `reload_project_models` drain outstanding work, drop bindings and tails, then `unregister` each ID. Discard late results.

Budget for `resident_bytes + overlap_bytes` plus driver alignment and staging. The first limit includes reserved growth. The second covers copies of retained levels while both allocations exist. Upload and operation quotas apply at dispatch. An oversized level stays queued. After a budget cut check `stats().over_budget_bytes` for locked or pinned storage. The scheduler uses `texture_compress` for all supported block sizes. The GPU adapter accepts tightly packed RGBA8.

## Optional fragment feedback

Append `FEEDBACK_WGSL` and bind writable fragment storage at group 2 binding 7 on supported adapters. Reset three consecutive 20-byte records per material with `FeedbackSlot::encode`. Call `cairn_track_mip(slot, in.uv, in.clip_position.xy, 0.0)` for slots 0 to 2 before branching in `fs_main`. Read back asynchronously, match the captured asset generation and pass decoded requests to the scheduler. The 4x4 sampling grid can miss small surfaces. Keep CPU visibility requests.

`isolated.rs` is a standalone rustc test root. The integrated crate adds Naga validation and the opt-in headless test `compact_tail_gpu_round_trip`.
