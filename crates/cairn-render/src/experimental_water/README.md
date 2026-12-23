# Experimental water pass

This module draws a finite, single-sided Gerstner patch for an above-water perspective camera. It uses rasterization, an analytic sky and sun, and optionally a mirror texture rendered by the caller. The surface has no fluid solver, ray tracing, scene tracing, temporal foam simulation or underwater camera model.

## Renderer contract

The integration owner can declare `pub mod experimental_water;` in the crate root. The module uses only the crate's existing dependencies and `crate::water_surface::WaterSurface`. No change to the forward shader is required.

Create one pass per water patch and attachment set. Recreate it when the camera buffer, color or depth texture, optional planar view, or target dimensions change. Use one camera and one water uniform per view in a submission.

```rust
use crate::experimental_water::{WaterInput, WaterPass, WaterSettings, WaterUniform};
use crate::water_surface::WaterSurface;

// Inside SceneRenderer, where the existing camera buffer is accessible.
let water = WaterPass::new(
    device,
    &self.camera_buffer,
    &target.depth.view,
    WaterInput::Scene { color: &target.texture, planar: None },
);
let surface = WaterSurface::calm_ocean(0.0);
let settings = WaterSettings::default();

// Each frame, after the opaque pass has ended and before editor overlays.
water.update(queue, &WaterUniform::new(&surface, &settings, elapsed_seconds));
water.record(encoder, &target.view);
```

- The existing `OffscreenTarget` has the required `COPY_SRC` usage. Scene mode snapshots its opaque color immediately before drawing into the same target. Render sky and opaque geometry first, preserving both color and depth. Move editor grid rendering after the water or disable it for this view to avoid treating the grid as submerged geometry.
- A render-attachment-only swapchain can use `WaterInput::Deep { format }` with the same opaque depth view. This entry point samples no textures. It draws deep-water tint, sky, sun and crest foam without transmission or contact foam. For the complete effect, render into a copyable offscreen target before presenting.
- Use a single-sample 2D target, full viewport, column-major WGPU matrices, Y up and meters. The depth attachment is `Depth32Float`, cleared to 1.0, compared with `Less`, and bound read-only with `depth_ops: None`. Scene mode also requires `TEXTURE_BINDING` on depth. The shader outputs a fully composited color with alpha 1 and blending disabled.
- By default, scene and mirror colors use the forward renderer's fitted tone curve. Sampling sRGB textures performs hardware decoding. The shader approximately inverts the curve, composites in linear light and reapplies it once. Clipped highlights cannot be recovered. For an actual scene-linear HDR input and output, set `linear_hdr = true` and tone-map downstream. Use a filterable format such as `Rgba16Float` for HDR.
- For planar reflection, supply a separate mirror color view in `WaterInput::Scene` and set `reflection_view_proj` to the matching mirrored camera matrix. Render the reflected scene without water, clipping geometry below the rest plane. Omit the direct sun disk to avoid duplicate glints. Optional prefiltered mips soften the reflection. The pass falls back to the analytic sky at the mirror frustum edge. It never creates a reflected scene by itself.

## Layout and cost

All shader resources use group 0. The pipeline infers bindings from the selected entry points. The vertex entry is `vs_water`.

| Binding | Resource | Used by |
| --- | --- | --- |
| 0 | Existing camera uniform, 272-byte prefix through sky color | All |
| 1 | 448-byte water uniform, 16-byte alignment | All |
| 2 | Opaque depth, `texture_depth_2d` | Scene, planar |
| 3 | Single-mip color copy, `texture_2d<f32>` | Scene, planar |
| 4, 5 | Mirror color and clamp-to-edge linear sampler | Planar |

One indexed draw uses 128 × 128 cells, 16,641 grid points, 32,768 triangles and 98,304 static u16 indices (192 KiB). Vertex positions come from the index. The CPU updates 448 bytes per frame. The vertex shader evaluates the first eight valid waves at most. Horizontal compression is capped at 0.98. Keep CPU and GPU wave counts and steepness within these limits for matching buoyancy. The default patch is 48 × 48 m. Adjust its bounds to the shot and keep enough cells per wavelength.

Each fragment evaluates six derivative-filtered slope waves with four procedural noise samples for phase variation, a GGX sun lobe, Schlick Fresnel and a sky gradient. Unresolved slope variance broadens the specular lobe. The foam branch adds two octaves of noise. The following counts describe resources. Actual GPU times depend on view coverage and hardware.

| Fragment entry | Extra color storage and copy per frame | Texture reads per fragment |
| --- | --- | --- |
| `fs_deep` | None | None |
| `fs_scene` | One full-resolution color snapshot and one copy | One or two depth loads and up to two color loads |
| `fs_planar` | Same snapshot plus caller's mirror render and optional mip generation | Scene reads plus up to one filtered mirror sample |

At 1920 × 1080 a snapshot occupies 7.91 MiB for RGBA8 or 15.82 MiB for RGBA16F. A copy reads and writes that payload. Reuse existing opaque depth in all variants. Profile on the intended GPU and account separately for the mirror scene and overdraw.

## Limits and checks

The Beer–Lambert term uses the metric distance to the unwarped opaque point. Shore foam uses the vertical gap. One bounded refracted offset samples bottom color, rejecting foreground, sky and large depth discontinuities. Hidden and offscreen geometry cannot be recovered. Clear depth selects the deep-water fallback. Read-only depth preserves the opaque buffer for later passes, so overlapping patches, self-occlusion at grazing angles and ordering against later transparent geometry need attention in the renderer.

After integration, run the CPU tests with `cargo test -j1 -p cairn-render experimental_water`. The opt-in `experimental_water::headless::optical_readback` test additionally needs `-- --ignored --test-threads=1`. It creates no window. It checks all three pipelines, depth occlusion, clear-depth fallback, shoreline foam and RGB attenuation against analytic values at 0.05, 1 and 4 meters using a controlled white mirror.

The 1280 × 720 diagnostic renders use the scene entry point, a synthetic sloped seabed, the engine sky shader and no mirror texture. The shore shot uses half-height calm-ocean waves. The sun shot uses the regular calm-ocean preset. Both use an sRGB target and the current forward tone curve. They exercise this pass in isolation, before editor integration.
