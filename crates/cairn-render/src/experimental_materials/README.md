# Natural materials for the Cairn forward pass

This directory is opt-in. It does not register a module, change a pipeline, allocate
bindings or alter existing materials. The renderer owner can expose `mod.rs` as
`experimental_materials` and append `WGSL` once to the scene shader source. The
only shader function required by `natural.wgsl` is the existing `direct_ggx`.
Both materials are dielectric. Use the original pipeline for metals and untagged
materials.

## Data contract

`NaturalParams` is a checked 32-byte value with 16-byte alignment. Use
`bytemuck::bytes_of(params.uniform())` for the two rows of floats. The WGSL
struct has the same name and layout. The host chooses the binding. Do not
repurpose `maps.w` (glTF normal scale) or `in.pbr.w` (procedural bump flag).
Include the new parameters in material cache keys if driven per draw. The
current imported texture cache groups by maps and normal scale, and the
untextured path shares a single bind group.

| Constructor | controls (byte 0) | optics (byte 16) |
| --- | --- | --- |
| `NaturalParams::rock(w, p, r)` | 0, wetness, porosity, Y sign | 0, 0, 0, film roughness |
| `NaturalParams::leaf(t, d, tint)` | 1, transmission, optical depth, Y sign | linear RGB filter, 0 |

All inputs must be finite. Wetness, porosity, transmission and filter channels
are in [0, 1]. Film roughness is perceptual in [0.04, 1]. Optical depth is
nonnegative, in half-value layers. The Y sign defaults to +1 for glTF.
`.with_inverted_green(true)` selects an unconverted -Y normal map.
`.two_sided()` selects the leaf pipeline even when transmission is zero.

* Rock body reflectance is multiplied by `1 - 0.45 p w`. Film coverage
  `w (1 - p (1 - w))` delays smoothing on porous stone. GGX alpha is interpolated
  towards the smoother of the dry surface and film. The film softens normal-map
  relief by up to half. These are artistic controls with the host's single
  dielectric F0 of 0.04. There is no extra coat lobe or physical water IOR.
* Leaves reserve `t` of linear base color for diffuse transmission. The back
  hemisphere receives `base * t * tint * exp2(-d)`, with a 0.96 dielectric
  factor and a cosine over pi in direct light. The remaining front diffuse
  color is `base * (1 - t)`. Both sides retain the host specular response.
  This is a diffuse thin sheet. It omits volumetric transport and directionally
  resolved subsurface scattering. The tint and depth can vary per fragment
  if the caller supplies a mask in a local copy of the parameters.

## Integration points

1. See `check_material_interface` in `probe.wgsl` for a Naga-validated example
   using the current `VertexOutput`, map flags, sun and shadows. The probe's
   bindings and entry points are for tests only. Use existing samples and
   derivatives once, before any divergent flow. Albedo is linear after sRGB
   sampling. Roughness comes from the green MR channel times `in.pbr.x`.
   Pass raw linear normal RGB in [0, 1] to `natural_normal`. In the current
   fragment shader `sampled` is already signed, so keep the raw sample before
   decoding. Pass zero scale for a missing map. Skip the procedural bump and
   architectural edge brightening on this path.
2. Supply the unit world normal and the tangent from `vs_main`. The importer
   and vertex shader already account for transform orientation. The helper
   orthogonalizes the tangent, falls back to the UV Jacobian when necessary
   and returns the geometric normal on a degenerate frame. Evaluate
   `natural_surface` once with unit view direction toward the eye. For leaves,
   the geometric normal selects the visible side of the entire mapped frame.
3. Use `s.n` and `s.roughness` throughout environment reflection, normal debug
   and direct light. Set metallic to zero. Replace each direct-light call
   with `natural_direct(s, v, l)` for both sun and punctual lights. Multiply
   once by incident radiance and visibility. Do not multiply again by N.L,
   AO, transmission, or another BRDF. Use `natural_shadow_cos` for the PCSS
   bias and box guard, and `natural_shadow_offset` for the signed bias direction.
4. Replace the ambient diffuse term with `natural_ambient(s, front, back)`.
   Use the host's irradiance-over-pi convention, evaluated with opposite
   normals and corresponding hemisphere weights for the two sides. Apply AO
   once to indirect light. Keep one existing specular IBL. For rock the
   opposite-side ambient input may be zero.
5. Set `cull_mode: None` on leaf draws in the scene, shadow and contact depth
   passes. The present importer ignores double-sided and alpha modes. An
   explicit material assignment, matching cutout coverage in all passes for
   masked foliage and host-side pipeline selection remain integration work.
   Keep the default opaque culling for rock.

## Verification

Run from the repository root in PowerShell 7 with the existing MSVC debug
cache. The script uses one rustc codegen unit, a single test thread and local
scratch. No Cargo build is needed.

```powershell
& ./crates/cairn-render/src/experimental_materials/check.ps1 -Gpu
```

Omit `-Gpu` to run just the two host tests and Naga validation. The headless
compute probe uploads eight real parameter records, uses the current scene's
GGX and reads back 29 vec4 rows. It checks dry identity, film endpoints,
handedness, -Y, missing/degenerate frames, normal scale, grazing views, both
leaf sides, optical attenuation, signed shadow bias and diffuse energy.

Measured on a GeForce GTX 1650 via Vulkan, with all four tests passing.

| Probe | Result |
| --- | --- |
| Roughness, dry / half-wet / wet, p = 0.8, film roughness = 0.12 | 0.800000 / 0.672547 / 0.120000 |
| Half-wet sealed rock, same dry and film roughness | 0.572014 |
| Leaf backlight G, base G = 0.6, t = 0.5, tint G = 1, d = 0 / 1 | 0.091673 / 0.045837 |
| Leaf RGB integrated over both hemispheres | 0.742212 / 0.982212 / 0.622212 |
| Opaque GGX reference G | 0.982173 |

The integral uses a white flat sheet, unit incident radiance, a normal view,
roughness 0.8, t = 0.5, d = 0 and filter (0.5, 1, 0.25), with 128 midpoint
samples in the cosine coordinate and analytic azimuth. It checks one lighting
configuration. It does not establish a general energy bound or frame cost.

The two 800 x 640 PNGs are actual Cairn headless renders of
`examples/stone-arch/arch.cairn`. An isolated test binary composed the
shader in memory for the fixture's textured dielectric sandstone. Both renders
use the same model, camera, original light, normal maps, disabled grid, disabled
stone edge brightening, p = 0.8 and film roughness 0.12. Wetness alone changes
from 0 to 1. A channel differed by more than 2/255 at 117,417 of 512,000 pixels.
Darkening dominates this view. There is no foliage in the fixture. No visual
foliage comparison, frame timing or production renderer integration was tested.
