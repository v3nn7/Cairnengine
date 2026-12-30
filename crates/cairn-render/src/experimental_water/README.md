# Experimental water pass

This module draws a finite, single-sided Gerstner patch for an above-water perspective camera. It uses rasterization, an analytic sky and sun, and optionally a mirror texture rendered by the caller. The surface has no fluid solver, ray tracing, scene tracing, temporal foam simulation or underwater camera model.

## Renderer contract

`SceneRenderer` draws the generated forest channel or an explicitly tagged Water marker. The marker takes priority. The standalone constructor works without forest resources.

Create one pass per water patch and attachment set. Recreate it when the camera buffer, color or depth texture, optional planar view, or target dimensions change. Use one camera and one water uniform per view in a submission.

`SceneRenderer` keeps the compiled pipelines on its device. Each water
entry point has one slot keyed by colour format. Leaving the river
frustum still releases the pass, bind groups and snapshot. Returning
reuses the compiled code with fresh attachments. A shaded forest with
an enabled river also prepares the current river variant if the opening
view misses the water. First use of another mode or colour format may
still compile a pipeline. The standalone constructor owns its pipeline.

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

The standalone pass uses group 0. The pipeline infers bindings from the selected entry points. The vertex entry is `vs_water`.

| Binding | Resource | Used by |
| --- | --- | --- |
| 0 | Existing camera uniform, 272-byte prefix through sky color | All |
| 1 | 448-byte water uniform, 16-byte alignment | All |
| 2 | Opaque depth, `texture_depth_2d` | Scene, planar |
| 3 | Single-mip color copy, `texture_2d<f32>` | Scene, planar |
| 4, 5 | Mirror color and clamp-to-edge linear sampler | Planar |
| 6 | Existing mirrored depth, `texture_depth_2d` | Generated planar river only |

One indexed draw uses 128 × 128 cells, 16,641 grid points, 32,768 triangles and 98,304 static u16 indices (192 KiB). Vertex positions come from the index. The CPU updates 448 bytes per frame. The vertex shader evaluates the first eight valid waves at most. Horizontal compression is capped at 0.98. Keep CPU and GPU wave counts and steepness within these limits for matching buoyancy. The default patch is 48 × 48 m. Adjust its bounds to the shot and keep enough cells per wavelength.

Each fragment evaluates six derivative-filtered slope waves with four procedural noise samples for phase variation, a GGX sun lobe, Schlick Fresnel and a sky gradient. Unresolved slope variance broadens the specular lobe. The foam branch adds two octaves of noise. The following counts describe resources. Actual GPU times depend on view coverage and hardware.

| Fragment entry | Extra color storage and copy per frame | Texture reads per fragment |
| --- | --- | --- |
| `fs_deep` | None | None |
| `fs_scene` | One full-resolution color snapshot and one copy | One or two depth loads and up to two color loads |
| `fs_planar` | Same snapshot plus caller's mirror render and optional mip generation | Scene reads plus up to one filtered mirror sample |

The generated forest river uses the internal `fs_river` or `fs_river_planar` entry. Group 1 shares the forest shadow atlas and comparison sampler (0, 1), cascade receiver (3), linear filter (4), air volume (5), current mist parameters (6) and projected cloud map (7). Switching between generated and authored water recreates the pass even on the same target. The river samples the sun atlas at the displaced water position, with four filtered comparisons nearby and one beyond 40 m. Close to a solar reflection in the first cascade, the forest river
blends in the opaque renderer's blocker search and 16-tap disk filter.
This refinement fades before the split or the tile guard band and
stops by 12 m. Cloud shadows multiply this visibility. Only direct scatter, foam lighting and the GGX highlight receive that attenuation. The mirrored hit and the opaque bottom already have their own lighting.

With canopy mist active the surface samples the same camera-to-surface transfer as the banks, including beyond the first 96 m. Below strength one the interface blends from clear air. The legacy planar lookup also fades out an analytical rain veil. The bottom already includes aerial perspective. The river filters the refracted bottom across four independently depth-tested neighbours for paths under 2.5 m, fading to one tap at 4 m. This costs up to three additional depth and three colour loads per shallow-water pixel. Neither river variant allocates a second shadow atlas or volume.

At 1920 × 1080 a snapshot occupies 7.91 MiB for RGBA8 or 15.82 MiB for RGBA16F. A copy reads and writes that payload. Reuse existing opaque depth in all variants. Profile on the intended GPU and account separately for the mirror scene and overdraw.

## Generated river current

The automatic channel uses two RGBA8 textures in group 1. Binding 9
covers the contact grid with 96 × 656 half-metre cells. The CPU samples
ground depth, reduces the effective cross section around stone shoulders
and distributes a nominal 5 m³/s according to depth raised to 1.5. The
discharge falls off in shallow end pools. Changes in cumulative discharge
across successive rows steer the current around bends. The packed channels
hold lateral and downstream velocity, original depth and local shear.
This is a fixed flow estimate for the generated bed. Moving objects and
rain do not change the discharge or water level.

Binding 10 contains two bands of periodic slopes in a 256² tile with nine
mip levels. Binding 11 repeats and filters it. The two textures together
use 601,428 bytes before GPU padding. The CPU keeps one 349,524-byte
spectrum across landscapes. Neither texture is uploaded per frame.
Two rotated scales travel at different speeds, with overlapping 2.8 s
and 1.7 s cycles. A sample resets only at zero weight. The pixel footprint
controls the mip level and residual specular roughness. The existing
Gerstner mesh still supplies vertical displacement and drop intersections.

The generated river's dedicated reflection camera reserves 5% of each
edge for perturbed hits, at unchanged resolution. Authored water and
mirrors keep their projection.
`SceneRenderer::set_river_current(false)` restores the analytical ripple
and bed-lighting paths while retaining the wider reflection camera.

## Depth-dependent river reflections

The river reads the same clipped depth attachment as the reflected
clouds. The mirror retains the main perspective camera's depth mapping.
Two gathers estimate the fraction of the view path beyond the water,
`1 - W_surface / W_hit`, first at the projected surface and then along
the perturbed direction. This keeps nearby contacts in place while
letting a reflected crown move with the normal. The shader estimates
the slope derivatives of that direction and filters the reflected
radiance with one central and four surrounding taps. It uses actual
reflected sky coverage, including in the rain.

Near grazing angles an additional depth probe prefers a nearer bank
above a thin gap in the clipped silhouette. All lookups are clamped
to valid texel centres. The first and exclusive end rows of the scissor
occupy two 12-bit fields in the previously unused W of wave 5's
amplitude. No additional target, scene draw or uniform bytes are needed.

This is a local approximation. Large deflections are compressed and
a single mirror depth cannot recover surfaces hidden from that camera.
Orthographic views and `SceneRenderer::set_river_parallax(false)` keep
the horizontal offset fallback. Disabling planar water uses the analytic
sky. Neither standalone nor authored water binds the extra depth.

## Generated river contacts

The forest also supplies a read-only storage buffer at group 1 binding 8.
Its first record gives the grid origin and dimensions. Each metre of the
48 × 328 m grid stores a half-open range into a packed list of stone
centres, contact radii and influence distances. The CPU finds waterline
intersections on the uploaded triangles and rejects dry contacts. A
landscape rebuild replaces this binding even if render targets stay the
same. Changing the clock, wind or rain reuses it. Authored and standalone
water need no contact buffer.

In the two river fragment entries the current travels along increasing
world Z. The local tangent rotates the upstream pressure wave, two
outgoing ripples and turbulent trail. The shader modifies the normal,
specular width and foam before shading and refraction. Two staggered
downstream samples keep bubbles moving across phase wraps. The wake fades
as the pixel footprint grows from 1.8 to 9.4 cm. The renderer method
`set_river_wakes(false)` disables the lookup and these disturbances.

The water and forest shaders share the wave uniform and rain hit functions in
`rain_grid.wgsl`. Two tile fields at 1.92 and 2.88 cells per metre stagger
ring start times. Splitting the fractional clock and cycle index keeps the
site stationary until its own wave ends. The pattern repeats after 640 s.
Near the generated river, the forest draws the incident drop and ballistic
spray at those same sites. With parallax disabled, wet river reflections sample four additional
facets displaced in the horizontal plane. This fallback stays within the
height range of the clipped mirror pass.

For shallow receivers a 2.5 cm finite difference of the transported slopes
estimates curvature at the sunlight entry point above the reconstructed
bed. With transport disabled, four analytical ripple carriers supply it.
The determinant of the projected ray bundle estimates the concentration
of light. Its influence is bounded and fades by 1.55 m of vertical depth.
This approximation reuses the visible surface's sun visibility, assumes
a locally flat interface for the entry point, and modulates the available
bottom colour. The opaque snapshot does not isolate direct irradiance.
Turning off wakes leaves this lighting term active.

## Limits and checks

The optical readback varies only the depth of a synthetic green mirror
with a black centre. It checks a sharp contact, a reflected background
through a rough lobe and restoration. Red rows outside the one valid
row detect any out-of-strip sample.

The optical readback also replaces an empty grid with a synthetic
obstacle at a 1 cm pixel footprint and verifies restoration without a
pipeline rebuild. It subtracts the corresponding deep-water pixel from
the shallow one to isolate bed illumination under direct sun and shadow.

The Beer–Lambert term uses the metric distance to the unwarped opaque point. Shore foam uses the vertical gap. One bounded refracted offset samples bottom color, rejecting foreground, sky and large depth discontinuities. Hidden and offscreen geometry cannot be recovered. Clear depth selects the deep-water fallback. Read-only depth preserves the opaque buffer for later passes, so overlapping patches, self-occlusion at grazing angles and ordering against later transparent geometry need attention in the renderer.

Run the CPU tests with `cargo test -j1 -p cairn-render experimental_water`. The opt-in `experimental_water::headless::optical_readback` test additionally needs `-- --ignored --test-threads=1`. It creates no window. It checks the three standalone pipelines, depth occlusion, clear-depth fallback, shoreline foam and RGB attenuation against analytic values at 0.05, 1 and 4 meters using a controlled white mirror. It also checks both forest variants with a synthetic sun blocker, half-strength cloud transmittance and an opaque coloured fog volume, then restores clear conditions.

The 1280 × 720 diagnostic renders use the scene entry point, a synthetic sloped seabed, the engine sky shader and no mirror texture. The shore shot uses half-height calm-ocean waves. The sun shot uses the regular calm-ocean preset. Both use an sRGB target and the current forward tone curve. They exercise this pass in isolation, before editor integration.
