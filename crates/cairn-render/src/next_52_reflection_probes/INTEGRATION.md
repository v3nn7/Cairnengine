# Local PBR reflections · task 52

This directory is self-contained. It does not register itself, change SceneRenderer,
or patch files on disk. The receiver works on scene-linear incident radiance. The
existing mesh shader still owns the material response. The existing SSR resolve
still owns hit confidence.

## Group 1 contract

Extend the scene group used by the mesh pipelines with `layout_entries()` and the
matching `atlas.entries()`. These bindings have fragment visibility.

| Binding | WGSL name | Resource |
| --- | --- | --- |
| 10 | `rp52` | 1,040-byte uniform. A 16-byte header and 16 records of 64 bytes each |
| 11 | `rp52_maps` | Filterable float cube array. Six square layers per probe |
| 12 | `rp52_sampler` | Linear minification, magnification and mip interpolation |

This leaves the sun map and sampler at 0–1, optional diffuse transport at 2,
cascades at 3 and local lights at 8–9. The prefilter is a separate compute
pipeline with its own group 0. Its bindings are private to that pass.

## Renderer handoff

1. When enabling the feature, expose `pub mod next_52_reflection_probes;` in
   cairn-render. No manifest changes are needed. Check the adapter for
   `wgpu::DownlevelFlags::CUBE_ARRAY_TEXTURES`. The bake also requires compute
   shaders and writable RGBA16F storage textures. Precomputed maps only require
   sampling. Keep the existing source and layout as a pair on unsupported
   devices, for empty sets, while captures are incomplete or on validation errors.
2. Build the probe set from the real `crate::probes::ReflectionProbe` descriptors
   in capture order, for example using `volume.reflection_probes()` on
   `crate::probes::ProbeVolume`. Select a stable set of at most 16 resident
   probes per draw or scene. More entries return an error. Zero gain disables a
   slot without shifting other cube indices.
3. At the two mesh shader creation sites in `renderer.rs`, compose the forward
   source once in memory. Supply it to both the ordinary Shaded pipeline and
   the existing SSR MRT builder. Add the layout and bind group entries before
   their respective creation calls. Leave camera, material, contact visibility,
   sky, diffuse transport and SSR passes unchanged.

```rust
use crate::next_52_reflection_probes as rp;

let set = rp::ProbeSet::new(volume.reflection_probes())?;
let atlas = rp::ProbeAtlas::bake(device, encoder, &set, captures)?;
let original = crate::forward_source::runtime_source(transport.is_some(), local_shadows.is_some());
let shaded = rp::forward_variant(&original)?;
shadow_layout.extend(rp::layout_entries());
// Create shadow_bind_group_layout using the extended shadow_layout.
shadow_entries.extend(atlas.entries());
// Create shadow_bind_group using the extended shadow_entries.
// Use shaded for the regular mesh shader. In the existing supported SSR branch:
let shaded_mrt = crate::next_07_screen_reflect::opaque_variant(&shaded)?;
```

This excerpt shows the order of operations. The renderer owns resource lifetime,
pipeline creation, error handling and queue submission. Preserve its optional
SSR branch. Refresh the scene bind group when the atlas changes. Reuse the
same resources between captures. An updated scene requires explicit recapture.

## Getting real off-screen content

Supply captured scene geometry or baked assets for all six directions. Surfaces
behind the camera or hidden from the current view can contribute when visible
from a probe. An object absent from its capture cannot be reconstructed by this
fallback. A single box approximates room boundaries and cannot resolve arbitrary
occlusion, moving objects or exact per-pixel ray intersections.

- Allocate one square, single-sample 2D array with `6 * set.len()` layers and
  `TEXTURE_BINDING | RENDER_ATTACHMENT` for raster captures. Prefer
  `Rgba16Float` in scene-linear HDR before exposure, tonemapping or UI. The
  loader also accepts `Rgba8Unorm` and automatically decoded `Rgba8UnormSrgb`.
- `set.capture_faces(near, far)?` yields the eye, view-projection matrix and
  array layer for each view. Order is +X, −X, +Y, −Y, +Z, −Z per probe.
  Render each into a D2 view of its single layer at mip 0. Use square depth
  cleared to 1 and normal Less comparison. Set `CameraUniform.view_proj`,
  `inv_view_proj` and `camera_pos.xyz` per face. Keep distinct buffer regions
  for views recorded in a single submission. The horizontal flip for WebGPU
  cube orientation requires `FrontFace::Cw` for the usual Ccw mesh pipeline.
  Include sky and opaque geometry. Disable SSR and local probe sampling during
  capture to avoid feedback. The module supplies matrices and filtering. The
  scene owner must issue the geometry draws and update stale captures.
- `ProbeAtlas::bake` records a single compute pass after all faces are ready.
  Submit before use. Mip 0 samples the sharp capture. Further levels use
  64 Hammersley GGX samples per texel with N = V = R and cosine weighting.
  At 128×128, each full RGBA16F cube chain uses about 1 MiB. Bake on changes,
  away from the frame loop. The finite sample count may leave variance around
  small bright sources.
- `ProbeAtlas::from_prefiltered(device, &set, maps)?` accepts an existing
  filtered array and avoids the compute pass. Each probe's `mip_count` must
  fit both the face size and the array. For a chain of M levels, bake level k
  at perceptual roughness k/(M−1). A one-level cube stays sharp.

## Spatial and SSR behavior

The receiver uses world position and `reflect(-v, n)` from the material route.
Sphere influence fades across `blend_distance` with smoothstep. Zero means a
hard cutoff. A supplied world-space AABB also bounds influence, so position the
box beyond reflective receivers that need full coverage. Put the capture point
strictly inside the box. From an interior receiver, intersect the ray with the
nearest forward exit plane, skipping parallel axes. Sample the cube along
`normalize(exit_point - capture_origin)`. An unboxed probe uses the outgoing
ray directly. Sample at `clamp(roughness, 0, 1) * (mip_count - 1)` and apply
linear tint and intensity.

For accumulated weight W and weighted radiance S, the result is
`original * max(1-W, 0) + S / max(1, W)`. Outside all local volumes the
original sky and analytic scene reflection survive. The existing global
inverse-distance fallback in `ProbeVolume::blend_reflection_weights` would
leak across rooms, so this receiver computes coverage per fragment.

`forward_variant` assigns that result to `env_radiance` just before the original
`ibl_spec` expression. It checks the anchor and validates WGSL with Naga.
The SSR attachment receives the same value that lit the opaque pixel. A miss
retains it. A hit applies the existing `confidence * response * (hit - fallback)`
delta, so Fresnel, intensity, AO and atmospheric transmission each apply once.
Do not add an extra reflection pass. The CPU reference `ProbeSet::resolve`
accepts a sampling callback and optionally a linear SSR color and confidence.
Passing `None` for the hit returns the unshaded fallback.

## Isolated verification

Run from this directory with Python 3 and a matching rustc toolchain. The small
helper reads the existing split debug build cache at `target/debug/build` and
links only the standalone test harness. It never invokes Cargo or downloads
dependencies. It requires an existing compatible debug build with rlibs and
fingerprints. Temporary files stay in a private subdirectory here.

```powershell
python -B verify.py
python -B verify.py --gpu
```

The second command includes both headless GPU tests. To save a fresh comparison,
set `$env:CAIRN_PROBE_PREVIEW` to a new PNG path inside this directory before
running it. `isolated.rs` imports the actual probe, SSR math, validation and
forward source modules plus the MRT composer. It checks group 1 ownership with
all four combinations of local-light shadows and diffuse GI with cascades. The GPU checks read
back known face colors, wall exclusion, partial coverage, roughness mips and
a small panel on the +Z face behind a camera facing −Z. The CPU test also
checks that moving the receiver moves the reflected panel out of the ray.

The supplied 1408×448 comparison is an isolated wgpu render of an analytic
room with two 128×128 HDR cubemaps and eight GGX levels. The left panel uses
spherical influence. The right panel enables room-box projection. Both use
the real receiver and the same scene. The orange ring on the floor shows
the correction. This fixture does not launch the editor or run the SSR marcher.
