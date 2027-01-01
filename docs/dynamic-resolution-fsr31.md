# Dynamic resolution and AMD FSR 3.1 integration audit

## Status

- **CPU controller:** implemented in `cairn-base::dynamic_resolution`; 5/5 isolated tests passed.
- **Desktop spatial DRS MVP:** implementation in `cairn-app/src/dynamic_view.rs`, opt-in via `cairn-app --project <path> --dynamic-resolution`. It keeps the surface at native size, renders matching lower-resolution color and depth through the existing renderer, and bilinearly resolves the final scene into the native surface. It samples full scene-render-plus-resolve GPU timestamps using four asynchronous slots. Native rendering is unchanged by default; enable per-project Desktop Player DRS in Project Settings, or explicitly override with the player flag. Shared compilation and the real headless GPU smoke both passed (2026-12-24).
- **Not implemented:** AMD FSR dispatch or frame generation, temporal super-resolution, the editor viewport integration. The runtime flag is explicitly spatial DRS and not FSR.
- No AMD library has been downloaded, added to the engine, installed or shipped.

## Existing Cairn renderer (inspection of local source)

Cairn uses Rust, WGSL, wgpu **30.0.2** (Cargo.lock). `GpuContext` selects a primary native adapter and requests optional timestamp queries; it does not require FSR's native capabilities. The desktop runtime renders into its surface, the editor into `OffscreenTarget` then the UI, and screenshot/MCP into separate headless targets.

| Requirement | Existing code | Gap |
|---|---|---|
| Render vs output extent | `renderer.rs::OffscreenTarget`, `SceneRenderer::render_to_view_with_mode`; one width/height governs the view and all attachments, editor viewport uses physical UI pixels | Split render and output extents, preserve UI native resolution, explicit aspect and shared depth/visibility rect |
| Linear color | `experimental_postfx::SCENE_FORMAT` RGBA16Float, temporary HDR input | Need native-compatible storage/output resource and explicit synchronization, not swapchain-as-UAV |
| Depth | scene depth uses Depth32Float; normal projection has finite far plane with [0,1] Z | Keep current convention and declare correct SDK flags; derive near/far from same view |
| Motion | `next_08_temporal_aa` keeps stable previous transform IDs and has an internal rigid motion pass (RGBA16F), camera reprojection in shader | Not an exported complete motion buffer. Produce all-pixel current-to-previous vectors, specify scale and sign with fixtures; include skinning, foliage, particles and alpha-tested geometry |
| Jitter | `next_08_temporal_aa::TemporalAa` and Halton `taa::TaaJitter` | SDK phase count/offset per render/output extent; jitter depth/color identically, without contaminating unjittered motion |
| Transparency | native temporal pass uses a softer mode with color clipping where skinning, foliage, water or clouds have no motion vectors; offline and debug views skip it | FSR needs reactive data/composition masks; do not silently enable temporal reconstruction for unsupported materials |
| Exposure | linear HDR scene, optional GPU meter, manual EV in post resolve | supply consistent exposure or SDK auto-exposure, normalized pre-exposure; no doubled tone map |
| Resolve | current temporal path resolves rigid opaque history before clouds/water; the softer mode resolves after them and before rain, then post and editor UI | FSR replaces the temporal resolve; never stack FSR and native TAA. Split pre/post-upscale effects; expose suitable motion/depth for pre-upscale composition |
| Timing | `next_47_gpu_timestamps` async ring, `SceneRenderer::opaque_pass_timing` reports opaque pass, can fall back to CPU encoding | DRS needs a complete, fresh GPU frame sample, including non-scaling costs; opaque-only or CPU/present timings must not drive it |

## Official AMD SDK feasibility

A practical non-ML target is the pinned **FidelityFX SDK v1.1.4 / FSR 3.1.4**. AMD documents it as MIT and provides native DX12 and Vulkan implementations. Keep the upstream license/attribution, inspect any exceptions and the exact binary redistribution terms; no code has been vendored. HLSL CS 6.2 (6.6 path where relevant) and Vulkan GLSL 4.50 shader capability requirements are distinct from WGSL. A GTX 1650 is above AMD's published GTX 10-series minimum for older FSR 3 **upscaling-only**, but below the published RTX 20-series minimum for FSR 3.1 **upscaling plus frame generation**. This does not certify FSR 3.1 on Cairn's adapter/driver or promise FPS. Test VRAM (4 GiB), format/storage and wave capabilities and actual image quality before enabling; leave frame generation out.

Native SDK integration cannot simply be issued inside the present wgpu command encoder. Local wgpu 30.0.2/wgpu-core explicitly rejects mixing its safe encoding API with raw HAL recording on the same encoder. Native DX12/Vulkan interop therefore needs a separate, backend-specific adapter that binds actual resources/handles, documents all lifetime and resource state transitions, preserves tracking and queue ordering, and uses the same device. Do not copy SDK shaders into an unverified single WGSL approximation. A validated full WGSL port is a separate large task and must retain upstream MIT notices if derived. Native-only capability/performance failure must fall back to native rendering; do not label a bilinear/CAS pass FSR.

### Ordered implementation stages (future; not implemented here)

1. Native-resolution presentation and a separate render extent; initially compare fixed 100%, 85%, 67%, 50% in a neutral test scene. Provide a spatial resize resolve with native MSAA/TAA decisions explicit and UI rendered at output extent. Verify all screen effects match the new sizes. Keep screenshots/debug modes deterministic.
2. Profile whole GPU frames asynchronously, attaching the controller generation and frame number to each timestamp submission. Exclude CPU/present timings and ignore delayed data after resize/mode changes.
3. Enable optional spatial DRS driven by `Controller`; native default, scale-change cooldown, no render scale changes while scene UI/screenshot state disallows them. On stale/no report retain last valid scale, on backend loss fall back to native. Retire old textures after GPU use; cap allocation, present native-sized final output, reinitialize histories at transitions. A later renderer may pool render allocations rather than reallocate each step.
4. Implement a portable, independently testable motion/depth/exposure/alpha-mask contract: static/camera/object/skin/foliage motion, disocclusion, translucent water, resize, camera cut, exposure change. Decide which effects execute before temporal upscale, which after.
5. Native FSR 3.1.4 backend proof with a licensed pinned SDK, real API creation and dispatch on DX12 or Vulkan first, followed by validation layers, resource state tracking and image tests. No frame interpolation, no engine fork.
6. 1080p native vs FSR Quality and Balanced benchmark on GTX 1650: same input path and settings, warm up, record whole GPU frame p50/p95, CPU and peak VRAM separately, check ghosting/shimmer around foliage and particles, compare native-sized screenshots. Only expose FSR/DRS settings when these tests pass.

## Desktop DRS MVP integration

The optional desktop wrapper keeps the existing renderer and its configuration. The project sidecar schema 2 exposes the default-off setting, target GPU budget in 30â€“120 FPS units and minimum scale of 50â€“100% in 5-point steps. A v1 or missing sidecar resolves to OFF. The CLI overrides are `--dynamic-resolution` (on) and `--native-resolution` (off), using the configured budget without modifying the project. In a valid 3D GPU render, timestamped boundary compute passes bracket the scene encoding and the optional upscale pass in the same submission. wgpu timestamp queries are mapped asynchronously; the wrapper does not wait on GPU readback in gameplay. Native devices without timestamp-query support or filterable RGBA8/BGRA8 output fall back before allocating DRS resources. A generation change rejects stale samples after render or output size changes and a lost/outdated surface. DRS can only operate on complete measurements; it does not use CPU encoding/present time. This measures GPU command execution between the boundaries, not CPU preparation, display latency, or transfers issued outside that bracket.

At reduced resolution the new intermediate owns actual physical color and depth dimensions. The existing renderer receives that extent for projection, jitter, post-processing and history-size validation; its normal temporal AA may run on supported opaque scenes. Spatial reconstruction reads the post-resolve LDR color, then presents at native resolution. Native size bypasses the intermediate entirely. Editor Scene view, deterministic screenshot capture, MCP captures, and headless simulation do not opt into this initial desktop-only wrapper; viewport picking/debug overlays and more advanced temporal upscaling require separate contracts.

The smoke test `cargo test -p cairn-app dynamic_view::tests -- --include-ignored --test-threads=1` exercises actual GPU timestamps, low-resolution color/depth, full-size output readback, and a deterministic controller-triggered resize on a small neutral scene. It is intentionally ignored by default to avoid contention with interactive graphics.

**Observed test (2026-12-24): PASS.** Actual render size 208Ă—117 (65%), native 320Ă—180 output, GPU boundary measurement 2.644 ms on the small fixture, valid nonuniform full-resolution readback. Separately, deterministic injected budget pressure selected 60% and forced a real replacement of the render attachments to 192Ă—108 while the native output remained 320Ă—180. The timing was measured on the real device; the resize pressure was test input, not a measured workload claim. Full performance characterization at production resolutions is a future benchmark, not an FPS guarantee. The multiplayer join launcher remains native until it has explicit DRS configuration.

## CPU controller

`dynamic_resolution::Controller` receives only fresh full-GPU timings tagged with its render generation and a monotonically increasing frame ID. It starts at the configured max resolution, maintains an EMA with 8% overload and 20% headroom thresholds, reduces quantum by 5 percentage points after 3 sustained overloaded samples, increases after 10 headroom samples, and waits six valid samples between changes. Bounds default to 60–100%; allowed configured scale is 50–100% on a 5-point grid. Output dimensions never change because of DRS, and the active attachments use exact rounded pixel dimensions. Output-size change or history discontinuity invalidates old samples; invalid/zero extents and NaN durations cannot allocate textures or trigger a change. The controller has no wgpu, FSR or platform dependency. Future callers must respect the generation contract and preserve the native-res UI.

## Sources (official; access 2026-12-24)

- [GPUOpen SDK v1.1.4 and MIT distribution](https://gpuopen.com/amd-fidelityfx-sdk-1/)
- [GPUOpen FSR 3.1.4 upscaler input, jitter, exposure and pipeline guidance](https://gpuopen.com/manuals/fidelityfx_sdk/techniques/super-resolution-upscaler/)
- [GPUOpen FSR 3.1 release, hardware guidance for frame generation](https://gpuopen.com/learn/amd_fsr_3_1_release/)
- [GPUOpen FSR 3 hardware guidance for upscaling-only](https://gpuopen.com/news/fsr3-announce/)
- [GPUOpen SDK v1.1.4 changes](https://gpuopen.com/manuals/fsr_sdk/whats-new/version_1_1_4/)
- [wgpu command encoder API](https://docs.rs/wgpu/latest/wgpu/struct.CommandEncoder.html), supplemented by installed 30.0.2 source and wgpu-core command tracking.
