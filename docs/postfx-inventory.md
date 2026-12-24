# Cairn post-processing inventory and directional lens flare

The production forward renderer is the source of truth. A CPU reference module or an editor component label is not evidence that an effect runs on the viewport.

## Enable the directional lens flare

In the editor select an entity, choose **Add Component → Lens Flare**. The renderer uses the scene's single directional sun, not the selected entity's transform. Hide the entity (including its parent) or remove the component to disable. A non-rendering visible entity with the tag `LensFlare` also enables it. There are no additional assets or textures to install.

Runtime/API override:

```rust
use cairn_render::lens_flare::{Settings, Quality};
renderer.set_lens_flare(Some(Settings {
    intensity: 0.6,
    quality: Quality::High,
}));
```

Zero intensity explicitly disables even an authored marker. None returns control to scene markers. Low takes five depth/radiance samples, High thirteen; intensity is finite/clamped to 0–2. The layer is omitted when the sun is behind the view, below the horizon, off screen, in an orthographic/debug view, or on an incompatible attachment/device.

### Render order

1. Forward opaque + screen reflections; temporal resolve if enabled.
2. Clouds, local mist, water, visual particles and mirror.
3. Exposure meter observes untouched scene-linear HDR.
4. A one-pixel visibility pass uses current opaque depth and pre-bloom HDR. Out-of-view or foreground depth rejects the sample. Visible sky radiance gates and tints the light source; a darkened sun thus produces less flare. Stable projection locates optical ghosts while jittered projection maps the depth footprint.
5. Existing HDR bloom.
6. Add the optics in scene-linear HDR, preserving alpha; final filmic resolve and display grid afterward.

This is an original stylized optical model: a localized halo, subtle veiling glare and faint axis-dependent internal reflections. It uses no copied lens texture, history, ray tracing or intermediate full-screen image. It is not a physical lens prescription, does not support local lights, and does not promise accurate translucent-object or cloud transmittance. Darkened solar radiance provides an approximate additional occlusion cue. Depth-based occlusion is real for opaque geometry. No formal performance benchmark has been made; two small GPU render passes, one drawing a single pixel and one drawing the viewport, run only when the mode is enabled and projected sun is visible.

## Existing effects (code audit)

| Feature | Actual viewport status | Work remaining |
| --- | --- | --- |
| TAA | Native temporal resolve with depth + motion history, active when enabled and shaded; skips unsuitable editor/grid or offline views | Moving/skinned and alpha-displaced coverage differs from rigid-surface history; review in game before tuning. |
| Spatial AA | Native 1/5/9-tap current-frame tangent filter in final resolve, fallback when temporal is disabled | This is an original spatial anti-aliasing filter, not branded FXAA/SMAA. |
| TAAU | Not hooked up. Current history/input/output dimensions are the same. | Separate render/output resolution and history ownership before reconstruction. |
| FXAA | Original 5-tap Fast Approximate AA wired into renderer/editor as a selectable alternative. Exact-source staged module CPU/GPU tests pass; newest integrated build pending. It is FXAA-inspired, not NVIDIA FXAA reference code. | Validate selected views and measure performance on real content. |
| SMAA | No reference edge/area/search pass in live path | Only add if justified by visual and GPU benchmarks. |
| CAS / sharpening | Original contrast-adaptive (CAS-like, not AMD FidelityFX CAS) mode wired into native final resolve. Exact-source GPU tests pass; latest combined editor build pending. | Profile on real content and GPU. |
| Dynamic resolution | Not wired; viewport dimensions flow unchanged into targets and final resolve | Separate render/output sizes, history resets/rescale policy, and a hysteretic GPU-budget controller. |
| HDR bloom | Native optional multilevel GPU pyramid before final resolve | Quality controls and benchmark per target profile. |
| Eye adaptation | Native optional exposure meter, camera-cut reset | Validate transitions per content and volume. |
| Tonemapping | Native custom filmic luminance curve in WGSL | CPU ACES, AgX, Reinhard and grading helpers are not the same runtime curve. Connect only after validating output/gamut. |
| Vignette / film grain / color grade / chromatic aberration | CPU references in `post_process.rs`, `tonemap_pass.rs`, `color_grading.rs` | Connect selected display-linear effects to the real final resolve. Labels alone aren't implementations. |
| Depth of field / motion blur | No native active pass found | Requires depth/focus and velocity-aware lookups/filtering; avoid fake global blur. |
| SSR | Actual optional scene-reflection pass before TAA | Screen edge / missing off-screen content remains an inherent limitation. |
| AO | Native half-res contact visibility affecting diffuse indirect; CPU SSAO hemisphere/bilateral reference separate | Not branded GTAO/full-screen reference SSAO; choose a measured improvement. |
| Global/local volume | Separate work underway; prior component label existed without these render controls | Verify integrated exposure/bloom override before claiming more fields. |
| Lens flare | Implemented as above; actual render snapshot test passed on GTX 1650. | Further artistic tuning and production-scene measurement. |

## Verification

Run the CPU tests with `cargo test -p cairn-render --lib lens_flare::tests --offline -j1`. The opt-in GPU test is `cargo test -p cairn-render --lib lens_flare_depth_and_hdr_gpu --offline -j1 -- --ignored --nocapture`; do not run while a user GPU workload is active. Set `CAIRN_LENS_CAPTURE_DIR` to an output folder to retain actual readbacks. Fixed camera, source, and exposure render both effect enabled and disabled; the separate occluder scene proves opaque depth rejection. Debug view and alpha are also checked. This is a focused test, not a production-scene performance benchmark.


## Contrast Sharpen (CAS-like)

This original, bounded luminance detail filter is not the AMD FidelityFX CAS algorithm and does not upscale. It adds four cardinal texture samples when enabled in the existing display-linear resolver, after tone mapping/spatial AA, regardless of TAA. High contrast edges are attenuated; hue is preserved through luminance scaling, and output stays bounded. Defaults are unchanged (off). Debug/bypass views and already mapped references are not sharpened.

Use Add Component → Contrast Sharpen on a visible entity for a scene-authored strength of 0.35 (or an empty visible entity tagged `ContrastSharpen`). View → Render Debugger has a strength slider from zero to one; setting it overrides the scene including OFF at zero for that renderer. Use scene sharpen returns to the authored setting. Runtime API: `SceneRenderer::set_contrast_sharpen(Some(0.35))` or `None`.

The exact-source isolated PostFx GPU test on GTX 1650 increased a low-contrast 9×9 pattern's adjacent sRGB difference from 11 to 15 at strength 1. Flat fields, a high-contrast step, debug output and alpha remained identical; switching back to zero restored the exact baseline. Original `headless_resolve` regression also passed. These checks are not a visual game benchmark; the current integrated editor must be built from all latest source changes before using its preview slider.

Lens smoke used authentic off-screen rendering at 160×96 from a compiled render snapshot: 2,225 pixels changed by more than one sRGB value with the sun visible, Low and High both worked, an opaque blocker removed the entire effect, and debug/alpha checks passed. This is diagnostic evidence, not a showcase or frame-performance benchmark.
## Fast Approximate AA (FXAA-inspired)

A separate test-only copy of PostFx demonstrates an original FXAA-inspired fast approximation: after a perceptual luma contrast gate, it estimates mixed-axis edge coverage with the four cardinal neighbors, softens diagonal stair-steps and isolated subpixel contrast, and leaves perfectly axis-aligned edges/straight strokes unchanged. Its native resolve takes one center load and up to four neighbor loads; unlike the existing Tangent filter it does not fetch four diagonal neighbors. It intentionally is **not** NVIDIA's FXAA implementation, does not supersample, and is ineffective for geometry absent from the source pixels. The mode is alternative, not additive, to existing spatial filters and is bypassed with TAA-owned frames.

The 9×9 real GPU stage test on GTX 1650 produced the diagonal pair 105/239 versus raw 0/255 and existing Tangent 99/241, with flat/axis/stroke/alpha/debug checks passing. Older resolve and contrast sharpen regression GPU tests also passed. This is a module test of the exact source now copied into the main project after freeze release. The new combined editor build still needs confirmation; no throughput benchmark has been made.
In the editor choose Add Component → Fast Approximate AA on a visible entity to author this fallback, or use an empty visible entity with tag `FastApproximateAA`. View → Render Debugger provides Scene (authored/default Tangent), Tangent, Fast Approx AA and Off. Off disables the spatial fallback only, not the existing temporal resolve. Use `SceneRenderer::set_spatial_aa_mode(Some(SpatialAaMode::FastApproximate))` or `None` for author control; enum is in `cairn_render::experimental_postfx`.
## Contact / AO / temporal audit

The active `contact_visibility.wgsl` pass rasterizes half-resolution depth and world geometry normals, evaluates horizon occlusion from eight directions × three rings in a 0.85-world-unit radius, and returns visibility plus receiver distance. Forward shading reconstructs with four depth-aware tent-weighted taps and applies it to indirect diffuse and specular visibility only. It is an original screen-space horizon contact AO, **not** HBAO+ or GTAO. `ssao_pass.rs` is a separate CPU reference. Existing cascade/PCSS directional shadows and local-map shadows affect direct visibility. The independent, opt-in SSCS layer now supplements directional sunlight while leaving this horizon AO unchanged. Avoid another redundant AO pass.

SSCS reuses existing half-resolution depth and geometry normals. A bounded twelve-sample world ray toward the actual sun (0.85 m) uses receiver-plane bias, finite thickness, lateral footprint and camera-depth rejection. It does not interpret unrelated foreground surfaces as contact occluders. Sky, off-screen or distant samples fall back to full visibility; receiver coverage fades between 20–40 m. A distinct optional RGBA16F signal channel reconstructs direct visibility by receiver depth. Combine with the directional shadow-map result using minimum visibility exclusively for direct sunlight and SunVisibility diagnostic; existing ambient and AO keep their original shadow value. Ordinary/default scenes use the original RG16F signal and no ray trace; the wider target and pipeline are created only when explicitly enabled. Auxiliary reflection captures disable this main-view-dependent effect. Limitations: opaque depth, half-resolution sampling may miss fine silhouettes/hidden geometry, no local lights/translucent blockers or dedicated temporal denoiser.

The SSR GPU pass has a deterministic depth/normal-aware twelve-tap spatial cone filter and no dedicated temporal history. The main TAA resolve follows SSR and already uses current/previous depth rejection, motion and YCoCg variance clipping. GI transport's incremental cache is not a generic temporal denoiser. Per-effect temporal denoising would need effect-specific confidence and history rejection; avoid a second blind TAA stage and budget history for the GTX 1650.

### Exact depth portability

The temporal rigid motion pass re-rasterizes the same mesh with read-only `Equal` depth. `Frame::apply_camera` copies the exact raster VP, and both forward `vs_main` and `rigid_vs` compute model then VP in the same order. Their position builtins now explicitly declare `@invariant` to prevent backend-dependent reassociation. A standalone actual wgpu 64×64 fixture used both production vertex entrypoints, a nontrivial model/projection, and real depth storage/Equal comparison: baseline and invariant both covered 341/341 matched pixels on GTX 1650, no mismatches. Naga validated both shaders; the library shader/layout unit also asserts position invariance. This addresses a portability warning, not a visual artifact proven to exist on this adapter.
### Sun Contact Shadows (SSCS) controls and proof

Add Component → Sun Contact Shadows on a visible entity, or tag a visible empty entity `SunContactShadows`. View → Render Debugger exposes Scene/On/Off separately from AO. Runtime: `SceneRenderer::set_direct_contact_shadows(Some(true))`, `Some(false)` or `None` for authored/default mode. Default is off. Existing SunVisibility diagnostic shows the actually combined direct visibility.

Actual GTX 1650 proof from the fresh compiled rendering snapshot: fixed scene, camera and shadow setup at 256×256 produced 168 darker pixels and zero brighter pixels when enabled (threshold >1 sRGB value). Explicit OFF equals default; authored marker equals explicit ON; indirect diagnostic is bit-identical. Separate actual ContactPass readback at 128×128 half resolution verified near blocker direct visibility 0, flat/remote foreground/far receiver/sky/disabled 1, AO and receiver distance exactly unchanged across RG16F and RGBA16F, and direct visibility still active with AO off. Turning off releases the wider target back to RG16F. Four CPU analytic cases and Naga validation of raw forward/base contact/composed contact passed. These are diagnostic renders, not a production-scene or GPU-throughput benchmark.