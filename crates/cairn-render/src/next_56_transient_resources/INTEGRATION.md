# Transient resources for Cairn render

This directory is an isolated implementation for Rust 2024 and the workspace's wgpu 30.0.2. The running renderer still uses its existing code. The steps below describe a future opt-in integration.

## Where to connect

1. Declare `pub mod next_56_transient_resources;` alongside `transient_pool` in `cairn-render/src/lib.rs` when integrating. Keep the existing module. Its `TransientImageDesc` converts directly to `TextureDesc` with one layer, one mip and one sample. No additional dependency or runtime shader is needed.
2. Keep a `TransientResources` at the site that owns the final queue submission for a view. Pass the matching device and queue from `GpuContext` or `HeadlessGpu`. Use separate pools for independent viewports and apportion the device budget across them. Recreate on device replacement or loss.
3. During viewport initialization, after a nonzero size is known, choose a budget in bytes. These limits are illustrative.

```rust
use crate::next_56_transient_resources::{
    Budget, BufferDesc, Scope, TransientResources, Viewport,
};

let mut pool = TransientResources::new(
    device, queue, Viewport { width, height },
    Budget { total: 256 << 20, textures: 224 << 20, buffers: 64 << 20 },
)?;
```

4. At the caller of `SceneRenderer::render_to_view_with_mode`, keep the depth view externally owned. The current water and screen reflection paths cache depth views. The example uses a temporary color target for a capture pass. `output_format` must match the renderer, `staging` must be an external unmapped `COPY_DST` buffer sized for the padded rows, and `pitch` is its aligned byte stride. Skip zero-sized views as in `GpuContext::resize`. Validate the new size before reconfiguring the matching target.

```rust
pool.resize(Viewport { width, height })?;
let mut frame = pool.begin_frame()?;
let color = frame.acquire_texture(
    crate::TransientImageDesc {
        width, height,
        format: output_format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
    }.into(),
    Scope::Viewport, "temporary capture color",
)?;
let mut encoder = device.create_command_encoder(&Default::default());
renderer.render_to_view_with_mode(
    device, queue, &mut encoder, frame.view(&color)?, depth_view,
    width, height, camera, scene, shading_mode,
);
let source = frame.view(&color)?.texture();
encoder.copy_texture_to_buffer(
    source.as_image_copy(),
    wgpu::TexelCopyBufferInfo {
        buffer: &staging,
        layout: wgpu::TexelCopyBufferLayout {
            bytes_per_row: Some(pitch),
            ..Default::default()
        },
    },
    source.size(),
);
let submission = frame.submit([encoder.finish()]);
// Map staging separately and unmap it before the next GPU use.
```

For an optional compute pass, insert the following after creating the encoder and before borrowing views. Initialize scratch memory before reading it. Bind the returned buffer in that same recording.

```rust
let scratch = frame.acquire_buffer(
    BufferDesc { size: 4096, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST },
    Scope::Fixed, "compute scratch",
)?;
encoder.clear_buffer(frame.buffer(&scratch)?, 0, None);
```

The examples assume a fallible caller such as an `anyhow::Result` function. In the existing headless path, `SceneRenderer::render_to_png` owns a submission. `render_to_view_with_mode` records into its caller's encoder. Keep `OffscreenTarget` and the separately submitted readback destination alive through their consumers. If pooling a readback source, encode its copy before the frame's final submission.

## Ownership and GPU completion

- Acquire all handles first, then call `view` and `buffer`. A view retains its texture, available via `.texture()`. For an array or mip chain create a suitable single-subresource attachment view as needed. Labels only describe the initial allocation.
- Each acquire removes one exact match from the free list. Keys include scope, width, height, layers, mips, samples, format and usage for 2D textures, or exact logical size and usage for unmapped GPU buffers. The free list uses a linear scan intended for small transient working sets. Reused contents are unspecified. Clear or fully overwrite before reading.
- Submit **all** command buffers using the leases via one `frame.submit(...)`. This consumes the guard and performs the actual `queue.submit`. Do not submit the same work separately. Do not retain or destroy cloned handles, views, bind groups or recorded commands for later use. Make `experimental_postfx::Input`, the water pass depth binding and screen reflection `Inputs` frame-local before pooling those particular internal attachments. Persistent history and CPU-mapped staging require separate ownership.
- Every tracked batch has an independent flag set by `Queue::on_submitted_work_done`. `begin_frame()` runs one nonblocking `device.poll(PollType::Poll)` and collects completed batches. Call `pool.poll()?` on idle ticks to make progress when rendering stops. No number of CPU frames releases an unsignaled batch. Dropping an unsubmitted frame discards its allocations. Handles from any other recording return `Error::StaleHandle`.
- Handle device errors via the engine's wgpu error policy. Size and usage checks use device limits, enabled features and portable format guarantees. Driver allocation failures, adapter-specific format extensions and pass or binding validation remain with wgpu.

## Resize, budgets and telemetry

`Scope::Viewport` requires an exact texture extent match. Mark a buffer with that scope if its contents or capacity depend on viewport size. A valid change drops idle viewport resources and marks pending ones for deletion on completion, even for a round trip through the same dimensions. `Scope::Fixed` resources survive. Repeating the same size is a no-op. A zero or oversized extent returns an error and preserves the last valid viewport.

All three budget ceilings include free, recording and pending allocations. Estimates count complete compressed blocks at every mip, samples and layers. Depth24Plus uses four bytes per pixel and combined depth/stencil uses eight. Buffers include wgpu-core 30's vertex tail byte and four-byte alignment. These estimates exclude driver tiling, heap alignment, external references, staging and unrelated resources. Multi-planar textures and mapped buffers are excluded.

When a request cannot fit even after freeing idle entries, it returns `BudgetExceeded` before eviction or creation. Otherwise, eviction uses the oldest available entries in a pressured class first, then the oldest available across both classes. Reduce optional work or retry on a later tick. `set_budget` refuses limits below protected residency with `BudgetInUse`. `trim_idle` releases all free entries.

Read `frame.snapshot()` or `pool.snapshot()` at HUD cadence. For each class, `resident = idle + recording + in_flight` in both bytes and counts. `retiring` is part of `in_flight`. Compare successive snapshots for interval allocations, reuses, evictions and rejections. The global peak records simultaneous residency. Completion statistics advance when callbacks are collected.

## Isolated checks

`isolated.rs` imports the original sibling descriptor module and the new production module. It requires matching prebuilt archives for `wgpu`, `pollster` and `image`. On this machine the debug cache has per-crate output directories. From this directory, in PowerShell 7, use the following with a compatible warm cache. Select matching archives manually if the most recent builds use different toolchains.

```powershell
$build = (Resolve-Path '../../../../target/debug/build').Path
$rlibs = Get-ChildItem $build -Recurse -File -Filter '*.rlib'
$macros = Get-ChildItem $build -Recurse -File -Filter '*.dll'
$deps = ($rlibs + $macros) | Select-Object -ExpandProperty DirectoryName -Unique |
    ForEach-Object { "-Ldependency=$_" }
$native = Get-ChildItem "$env:USERPROFILE/.cargo/registry/src/*/windows_x86_64_msvc-*/lib" -Directory |
    ForEach-Object { "-Lnative=$($_.FullName)" }
$externs = foreach ($name in 'wgpu','pollster','image') {
    $archive = $rlibs | Where-Object { $_.Name -like "lib$name-*.rlib" } |
        Sort-Object LastWriteTime -Descending | Select-Object -First 1
    "--extern=$name=$($archive.FullName)"
}
$deps + $native + $externs | Set-Content ./rustc56.args -Encoding utf8NoBOM
rustc --edition 2024 -D warnings --test ./isolated.rs -o ./isolated56.exe '@rustc56.args'
if ($LASTEXITCODE -eq 0) { ./isolated56.exe --test-threads 1 --include-ignored }
```

Omit `--include-ignored` to skip the two native GPU tests. Set `$env:CAIRN_56_PREVIEW = '1'` for an optional PNG with the process ID in its name. Only the tests use bounded waits. The probe shader is private to `headless.rs`.

The isolated run passed 13 deterministic tests and two headless tests on a GeForce GTX 1650 using Vulkan. Four draw submissions allocated two textures and one uniform buffer, reused them two and three times respectively, and reached 1,187,856 estimated bytes. Trimming brought pool residency to zero. The repeated daylight readback matched byte for byte.

![GPU readbacks from the test shader showing initial allocation, reuse with a changed uniform, and a wider viewport after resize](Cairn-56-GPU.png)

The three panels show 384 x 464, 384 x 464 and 640 x 464 GPU readbacks. This is an isolated diagnostic scene. Full engine integration and other backends remain untested.

