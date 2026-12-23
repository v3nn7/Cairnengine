# HDR bloom for CairnEngine

This directory is opt-in. The renderer does not register or call it yet.
The standalone test root imports the existing `experimental_postfx` module
directly. No manifest, HDR, resolve or shared shader edits are required by the pass.

## Integration point

1. When wiring the feature, declare `pub mod next_55_hdr_bloom;` in the render
   crate root. Keep one `Option<crate::next_55_hdr_bloom::HdrBloom>` per device
   and viewport. Initialize it with `HdrBloom::new(device).ok()` on opt-in and
   recreate it if the device changes. Keep existing scenes opted out until
   their lighting has been reviewed.
2. In `SceneRenderer::render_to_view_with_mode` keep the exact `settings`
   and `scene_view` from `self.post_fx.prepare(device, width, height, settings)`.
   Finish opaque rendering, reflections, temporal reconstruction into
   `scene_view` if enabled, clouds and water. Close all render passes.
3. Record any luminance histogram or exposure adaptation against the original
   scene **before** bloom. A combined meter-and-resolve helper must expose
   the interval between those operations for this ordering to work. The
   separate `next_09_auto_exposure` proposal is not wired by this module.
4. Insert the following at the existing `self.post_fx.encode` site, preserving
   that one resolve call. Leave the display grid, overlays and UI afterwards.

~~~rust,ignore
use crate::next_55_hdr_bloom::{Budget, Settings as BloomSettings};

if let Some(bloom) = self.hdr_bloom.as_mut() {
    let _outcome = bloom.record(
        encoder,
        scene_view.texture(),
        settings,
        BloomSettings::default(),
        Budget::default(),
    );
}
self.post_fx.encode(encoder, color_view);
~~~

Use the same device for the encoder, texture and pipelines. The input is a
single-layer, single-mip, single-sample D2 `SCENE_FORMAT` (`Rgba16Float`)
texture with `TEXTURE_BINDING | COPY_DST`. The existing PostFx attachment
already has these flags. The pass samples the unexposed scene, renders a
separate full-size HDR result and copies it back to that exact attachment.
PostFx retains its original bind group. Consumers needing the original
radiance must run before the copy. Do not feed the temporal history, the
swapchain or an already tone-mapped image into this pass.

`record` returns `Ok(Plan)` on success. `Err(Skip)` records no commands,
releases cached targets and leaves the original scene ready for resolve.
`exposure_ev: None` covers debug and already mapped views. EV magnitude,
spatial AA, display encoding and camera history are never read or written by
the filter. PostFx applies the camera gain and display transform once.

## Controls and light redistribution

| Setting | Default | Behavior |
| --- | ---: | --- |
| `threshold` | 1.0 | Scene-linear Rec.709 luminance |
| `knee` | 0.5 | Transition half-width in scene units, clamped to [0, threshold] |
| `intensity` | 0.15 | Fraction of the extracted signal redistributed, clamped to 0–1 |
| `scatter` | 0.7 | Coarse-scale weight per reconstruction, clamped to 0–1 |
| `max_signal` | 32.0 | Highest extracted channel, scaled uniformly across RGB |

The extraction curve uses `d = Y - threshold`. Zero knee gives
`max(d, 0)`. Inside `abs(d) < knee` the excess is
`(d + knee)² / (4 * knee)`. Outside that interval the hard formula applies.
The shader scales RGB by the excess divided by luminance and limits
outliers without changing their hue. Extraction precedes the first
reduction so a single bright source pixel can seed the halo. Odd sizes use
area-weighted footprints and ceil division, including one-pixel axes.

Coarse levels use four bilinear samples. Reconstruction blends the filtered
coarser level into the loaded finer level with weights `scatter` and
`1 - scatter`. No pass samples its own render attachment. The final RGB is
`scene + intensity * (reconstructed - extracted)`. This moves light out of
bright cores and avoids adding a global gain on flat fields. Alpha is
copied from the source. Non-finite RGB components become zero and output is
bounded to the finite FP16 range. Quantization, clamped edges and odd
grids can introduce a small energy difference.

## Resource bounds

`Plan::new` preflights size and texture payload before allocating. The
default limits are 6 levels, 12 render passes and 128 MiB per view. The
hard cap is 8 levels. Zero scatter uses only the finest level. The planner
drops coarser levels to fit the byte and pass budgets and skips if even the
first level and composite do not fit. Zero intensity, zero signal limit,
zero levels, empty sizes and 1×1 sources also skip.

For N levels the work is 2N fullscreen draws at their respective sizes
plus one full-resolution texture copy. The payload is 8 bytes times
the sum of the full-size output pixels and all ceil-halved levels.
Reconstruction reuses the same pyramid. Stable frames reuse targets,
bindings and uniforms. Changes to settings or input identity refresh
immutable bindings. Size or level-count changes replace the targets.

| Scene size | Draws | Additional texture payload |
| --- | ---: | ---: |
| 1920×1080 | 12 | 22,117,680 bytes |
| 3840×2160 | 12 | 88,468,800 bytes |
| 7680×4320 | 0 | Skipped with default budget |

The byte limit excludes the existing scene, driver padding, in-flight
frames, pipelines and a 32-byte uniform. Actual resident VRAM and
GPU time depend on the backend and workload. The device needs filterable,
blendable `Rgba16Float`, two sampled textures, one filtering sampler,
one uniform and one color attachment. The pass submits no work itself
and performs no CPU readback.

## Isolated verification

Run from this directory. The planner needs only Rust 2024.

~~~powershell
rustc --edition=2024 -D warnings --test plan.rs -o _plan_tests.exe
.\_plan_tests.exe
~~~

For the GPU suite, `isolated.rs` uses the real sibling PostFx and its
shader. Use prebuilt libraries matching the active compiler and workspace
(wgpu and naga 30, bytemuck, pollster and image). This example prepares
a rustc response file for the existing Windows per-crate cache layout.
With a flat cache use the matching `-Ldependency=...` and `--extern`
paths instead. The commands do not invoke Cargo.

~~~powershell
$env:TEMP = (Get-Location).Path
$env:TMP = $env:TEMP
@"
from pathlib import Path
t = Path('../../../../target/debug/build')
dirs = [p for p in t.glob('*/*/out')
        if any(f.suffix in ('.rlib', '.dll') for f in p.iterdir())]
args = ['-Ldependency=' + str(p) for p in dirs]
for name in ['wgpu', 'naga', 'pollster', 'bytemuck', 'image']:
    libs = (t / name).glob('*/out/lib' + name + '-*.rlib')
    lib = max(libs, key=lambda p: p.stat().st_mtime)
    args.extend(['--extern', name + '=' + str(lib)])
with open('_test_deps.rsp', 'x', encoding='utf-8') as f:
    f.write('\n'.join(args) + '\n')
"@ | python -B -
rustc --edition=2024 -D warnings --test isolated.rs '@_test_deps.rsp' -o _bloom_tests.exe
.\_bloom_tests.exe next_55_hdr_bloom --include-ignored --nocapture --test-threads=1
~~~

Omit `--include-ignored` on machines without a headless adapter. The module
filter excludes unrelated PostFx tests. On a GeForce GTX 1650 using Vulkan
all 8 module tests passed, including Naga validation and both GPU tests.
The four standalone planner tests are part of that same count. The 128×128
interior impulse test measured 7.995070 units of red radiance after
redistributing 8.0 across four levels. The HDR readbacks at −3 and +3 EV
matched. A separate PostFx draw verified one stop on a constant image.

[GPU comparison](Cairn-55-HDR-bloom.png) shows two 640×400 views of the
same synthetic HDR fixture with zero EV, identical spatial AA and the
existing PostFx sRGB resolve. Only bloom intensity changes, from zero to
0.15. The preview test writes a PNG only when `CAIRN_BLOOM_PREVIEW` is
set and uses `create_new` to protect an existing comparison. This is an
isolated render. Editor integration and frame-time profiling remain untested.
