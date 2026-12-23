# Profiling Cairn render and compute passes

1. Declare `pub mod next_47_gpu_timestamps;` beside `gpu_timer` in `lib.rs`. In `context.rs`, OR `optional_features(adapter.features())` into the existing device feature mask in `GpuContext::new`, `GpuContext::new_headless` and `HeadlessGpu::new`. Only `TIMESTAMP_QUERY` is requested when supported. No production shader or dependency changes are required.
2. Keep `profiler: Option<GpuPassProfiler>` and `profile_index: u64` on `SceneRenderer`, initialized to `None` and `0`. Its constructor has no queue. Initialize lazily in `render_to_view_with_mode` after instance preparation and before contact passes. Recreate on device replacement.
3. Use a single guard per rendered view. For example, with the existing encoder and descriptor in scope,

```rust
let profiler = self.profiler.get_or_insert_with(|| GpuPassProfiler::new(device, queue));
let mut frame = profiler.begin_frame(self.profile_index, encoder);
self.profile_index = self.profile_index.wrapping_add(1);
{
    let mut pass = frame.begin_render_pass(&shadow_desc);
    pass.set_pipeline(&self.shadow_pipeline);
    // Existing shadow draw calls.
}
// Record the remaining passes on this frame.
frame.finish();
```

Replace `encoder.begin_render_pass` for shadow, scene and grid. Keep stable labels. Use `frame.begin_compute_pass` for compute. Pass `&mut ProfiledFrame<'_>` into profiled contact, water and post-FX helpers. Use `frame.encoder()` for copies or uninstrumented helpers. Descriptors with their own timestamp writes bypass profiling. Finish after the last pass, before the caller's unchanged `queue.submit`. Dropping the guard aborts the sample.

`begin_frame` polls once if needed. After the final submission, `profiler.poll()` can run on a later event-loop tick. Never wait for profiling. Read `snapshot()` at HUD cadence and label by `source` (`GpuTimestamp` or `CpuEncoding`). CPU values measure host recording only. `last_frame_index == None` means no sample yet. Busy slots, overflow and failed readbacks skip entire samples. Defaults are three slots, 64 passes and EMA alpha 0.15.

`timings.total_last_ms` sums measured passes. For current shares use `last_passes()` durations divided by the positive total. The existing `GpuTimer` aggregates repeated labels per frame and keeps EMA history for intermittent labels, so its historical `share_of_frame` can exceed 1. The two ignored headless tests exercise CPU fallback and real GPU timestamps. Only the latter uses `probe.wgsl`.
