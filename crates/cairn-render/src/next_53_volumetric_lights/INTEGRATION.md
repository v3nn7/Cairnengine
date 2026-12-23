# Local volumetric lights (53)

This opt-in module is self-contained under `cairn-render/src/next_53_volumetric_lights`.
It has no registration or call site in the shared renderer. The isolated GPU
fixture uses the same pass, atmosphere WGSL, depth type and HDR resolve.

## Host contract

For a future integration, expose `next_53_volumetric_lights` from the render
crate. Keep a `VolumePass` per device and view. Create it once with
`VolumePass::new(device, None)` to inherit the current atmosphere defaults.
With a custom `Mist`, pass its `overrides()` to the sky and forward fragment
pipelines too. Recreate those pipelines together when the overrides change.
Invalid mist parameters return `None` before allocation.

In `SceneRenderer::render_to_view_with_mode`, use the exact `cam_uniform`
and scene snapshot that drew the view. Retain the camera jitter applied by
`temporal_frame` so the inverse matches the depth buffer. Place the call
on `scene_view` after opaque geometry, screen reflections, temporal resolve
and the cloud pass, immediately before the `water_marker` block. This keeps
local scattering out of opaque history and lets water snapshot it before
`self.post_fx.encode`. Here `volume` is a persistent `&mut VolumePass`.

```rust
use crate::next_53_volumetric_lights::{Budget, Frame, scene_shapes};

let shapes = scene_shapes(scene);
if let Some(frame) = Frame::plan(&cam_uniform, shapes, [width, height], Budget::default()) {
    let recorded = volume.record(device, queue, encoder, scene_view, depth_view, &frame);
    if recorded {
        let stats = frame.report();
        log::trace!("Volumetric lights {stats:?}");
    }
}
```

Record at most once per instance per queue submission, since the uniform
uses `Queue::write_buffer`. The pass owns a 336-byte uniform, a pipeline and
one cached bind group. It rebinds replacement depth views even at the same
resolution. It allocates no history or auxiliary color texture.

* Use full, single-layer, single-mip, single-sampled views of identical size.
  The HDR target is `experimental_postfx::SCENE_FORMAT` (`Rgba16Float`,
  render attachment). The input is `DepthTexture::FORMAT` (`Depth32Float`,
  texture binding), stored after opaque rendering. Use perspective projection,
  +Y up, metres and forward WebGPU depth in [0, 1] with clear value 1.
  A stale extent, sample count, texture format or missing usage returns
  `false` from `record` before issuing commands.
* Group 0 bindings 0 and 1 are the private view uniform and depth texture.
  The draw loads the current HDR target and adds RGB with factors One/One.
  The RGB write mask preserves alpha. No scene color sampling, exposure,
  tone mapping, glow sprites, second solar term or second application of fog.
* `CameraUniform` supplies position/range, RGB/intensity, view matrices, eye
  and the active slot count in `debug_flags.y`. Only Shaded mode is eligible.
  `scene_shapes` walks the first four effectively visible non-directional
  entities in camera order, including zero-intensity slots. Reuse the resulting
  array if the scene hierarchy, visibility, ordering and transforms are static.
  `Frame::plan` only inspects four slots.
* `LightComponent` has no angles. Spot direction uses transformed local -Z,
  with 25°/35° inner/outer half-angles matching the proposed local shadow
  module. Replace entries with `Shape::Spot { axis, inner, outer }` in world
  space and radians or use `Shape::Off` per slot. Require a nonzero axis
  and distinct cosine thresholds with 0 ≤ inner < outer < π/2. The forward
  material shader still treats local slots as points until its owner adds
  cone attenuation there. The fixture applies matching cones to its surfaces.

## Work and transport

The default budget allows 4 lights, 12 steps per light and pixel, 64 m of
view distance and 24,000,000 sample evaluations per view. Setting any limit
to zero disables the effect. The supported step interval is 2–32. No feasible
draw, debug shading or an invalid projection returns `None`. Input guards
reject nonfinite lamps, ranges over 100 km, peak channel power over 1e10
and viewport axes outside 1–65,535 pixels.

The planner projects conservative bounds of each sphere or spherical sector,
clips the scissor to the viewport and ranks by luminance divided by squared
eye distance with the camera slot as a stable tie break. It reserves two
samples per pixel for each affordable light, then distributes extra steps
round-robin. A rejected large light leaves room for a smaller one.
`Report::sample_bound` is the sum of scissor width × height × assigned steps
in u64. The budget bounds covered-pixel quadrature work. Timing, helper lanes,
depth loads and draw overhead depend on the GPU. At higher resolutions fewer
steps or lights may fit. The cap is independent for each view.

`VOLUME_WGSL` includes the existing `experimental_atmosphere/atmosphere.wgsl`
once. It shares `CA_MIST_*`, `CA_RAYLEIGH`, `CA_AEROSOL`, `CA_HEIGHTS`,
`ca_mean_mist` and normalized `ca_hg`. The local optical-depth expression
follows the finite-distance branch of `ca_transport`. If that model changes,
update `vl_tau`, `vl_scatter` and the numerical reference together.

Each camera ray stops at opaque depth or the distance cap. Analytic sphere
and positive cone intersections restrict the integration interval. Equiangular
midpoint quadrature concentrates samples near the emitter. A linear fallback
handles very small angular spans. The integrand is

```text
T(eye, p) · T(lamp, p) · radiant_intensity_RGB · window² / max(d², 0.01)
    · smooth_cone · [σ_R P_R(μ) + 0.90 σ_A HG(μ, 0.76) + 0.97 σ_M HG(μ, 0.62)]
```

Here μ is the dot product of the incoming photon direction and the direction
to the eye. Both legs use Beer–Lambert transmission, dry-air midpoint density
and analytical mean height mist. The finite range window and 10 cm core
follow `shader.wgsl::punctual_attenuation`. The scene's intensity scale is
used directly. Each emitter is capped at 15,000 per channel for FP16 headroom.
Clearing mist still permits dry-air scattering.

This implements single scattering. Opaque depth handles camera visibility.
There is no shadow-map query between a local light and a sample, transparent
or water depth, multiple scattering, temporal history or automatic matching
of new exposure or atmosphere settings. A light behind an opaque obstacle can
still illuminate visible air. The projected scissors can be conservative near
the eye. A hard sample cap may cause a change of quality at a budget boundary.

## Isolated verification

`isolated.rs` is an independent Rust 2024 test root. It imports the real
camera, depth and post-processing sources. Use matching, already-built
`cairn_scene`, `glam`, `bytemuck`, `wgpu`, `naga`, `pollster` and `image`
rlibs from the same build. The local ignored `scratch/run.args` is a rustc
response file with `--edition=2024`, `-Ldependency=<dir>` for the cached
dependencies and one `--extern` plus `name=<path.rlib>` per crate. Rebuild
that list from local artifacts if the cache layout changes. No Cargo invocation
or registration of the module is needed.

Run these PowerShell commands from the repository root with the local response file.

```powershell
$dir = 'crates/cairn-render/src/next_53_volumetric_lights'
$scratch = Join-Path $dir 'scratch'
rustc "@$scratch/run.args" --crate-name verify53 --test -Dwarnings "$dir/isolated.rs" -o "$scratch/verify53.exe"
if ($LASTEXITCODE -ne 0) { throw 'Isolated compilation failed' }
& "$scratch/verify53.exe" next_53_volumetric_lights --test-threads=1
# Optional GPU-only checks. Leave CAIRN_53_PREVIEW unset to skip writing a PNG.
& "$scratch/verify53.exe" next_53_volumetric_lights --ignored --test-threads=1 --nocapture
```

Set `CAIRN_53_PREVIEW` to a fresh PNG path under `scratch` for a gallery
readback. The test compares the same geometry with and without the pass.
It uses a synthetic 960×540 gallery with two spots, a point and a mist
extinction of 0.065/m. It does not launch the engine or exercise the editor.

The isolated Vulkan run passed eight CPU/Naga and two GPU tests. The gallery
used three draws, 16 steps per light and a 16,554,240 sample upper bound.
64,749 pixels brightened by over 12/255 in at least one RGB channel.
For a red point lamp, the 1×1 FP16 result was 0.02709961 against 0.02705979
from 16,384 uniform-distance CPU samples. At extinction 0.16/m the values
were 0.86718750 and 0.86579037. A 0.018 radian outer half-angle gave
0.00017703 and 0.00017705. Exact pixel counts can vary across adapters.
