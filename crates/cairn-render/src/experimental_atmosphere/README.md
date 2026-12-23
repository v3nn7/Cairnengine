# Outdoor atmosphere for Cairn

This module is opt-in. It assumes world space in metres, +Y up, linear RGB
and the current camera and shadow layouts. The existing renderer remains the
owner of pipeline creation and tone mapping.

## Integration

1. Declare `mod experimental_atmosphere;` in the render crate and import
   `crate::experimental_atmosphere as air` in the renderer.
2. For the sky pipeline use `wgpu::ShaderSource::Wgsl(air::SKY_WGSL.into())`.
   Keep `vs_sky`, `fs_sky`, the camera binding at group 0, binding 0 and the
   existing target format. The sky vertex shader uses the same full-screen
   triangle and forward depth convention as the current renderer.
3. In the scene WGSL, replace the old 12–58 m distance fog and final mix
   after direct and local lighting. Preserve any intentional editor ground
   boundary fade. The ordinary outdoor call is

   ```wgsl
   var final_rgb = cairn_aerial_perspective(lit, in.world_pos, 0.0);
   ```

   For the finite demo plane only, pass `ground_edge_fade` as the third
   argument. Set its ramp to reach 1 at the actual plane edge. The existing
   `is_ground` heuristic also catches flat terrain and paths near world Y = 0.
   Keep debug shading and the final tone map after this call.
4. Compile that scene module with the helper text appended once.

   ```rust
   let source = [include_str!("shader.wgsl"), air::SURFACE_WGSL].join("\n");
   let shader_source = wgpu::ShaderSource::Wgsl(source.into());
   ```

   Once `shader.wgsl` calls the helper, also pass this combined source to
   `shader_check.rs` in its built-in shader test. A raw file check would
   otherwise report an undefined function. Validate the sky with `SKY_WGSL`.

The scene source must provide `camera`, `shadow_map` and `shadow_sampler`.
The sky reads only the prefix through `camera.sky_color`. Both use the
negated scene light direction. If migrating to a shared HDR post-pass,
return `vec4f(hdr, 1.0)` from `fs_sky` and remove the scene's inline tone
map together. `ca_sky` returns linear HDR for an optional environment lookup.
The existing surface reflections and diffuse GI are independent.

## Controls and cost

Set WGSL overrides by name in the fragment compilation options. Use
identical mist values on both pipelines. Changes require pipeline creation.

| Override | Default | Effect |
| --- | ---: | --- |
| `CA_MIST_BASE_M` | 0 | Valley floor in world Y. Density is constant below this height. |
| `CA_MIST_HEIGHT_M` | 13 | Height in metres for an e-fold drop in droplet density. |
| `CA_MIST_EXTINCTION` | 0.0024 | Extinction per metre at the floor. Zero clears the local mist. |
| `CA_MIST_RANGE_M` | 1800 | Limit on the local layer along the ray. Dry atmosphere remains. |
| `CA_SHAFTS` | false | Scene only. Enables up to three comparison samples from the existing shadow map. |

The default path uses arithmetic only, with no ray marching, history,
extra textures or render passes. It integrates exponential mist analytically,
including horizontal rays and floor crossings. The more expensive editor
boundary blend also evaluates the sky on affected fragments. Optional
shadow samples estimate sunlight within the first 24 m and fade near the
orthographic light frustum edge. They affect direct in-scattering alone.
Leave them disabled for low GPU budgets or when using another shadow projection.

The dry sky approximates a curved atmospheric column using Rayleigh and
Henyey–Greenstein scattering. Aerial perspective uses a midpoint dry-air
density for local outdoor distances. The layers use Beer–Lambert transmission
and a constant source per layer. The diffuse fill, sky gain, solar disc
brightness and below-horizon ground are scene-scale approximations.
The mist is stratified in world Y. It has no terrain-following density,
local weather, multiple-scattering solver or shadowed sky pixels. For a
higher valley set the base to the floor elevation. For a clear ridge try
0.0006 per metre. Dense morning mist can start around 0.006 per metre.

## Validation

After registering the module, run the Naga tests with
`cargo test -j1 -p cairn-render --lib experimental_atmosphere::tests`.
On a machine with a wgpu adapter, run
`cargo test -j1 -p cairn-render --lib experimental_atmosphere::gpu -- --ignored --test-threads=1`.
The latter dispatches one compute invocation and reads back seven vectors.
It checks zero distance, horizontal and reversed paths, floor crossings,
transmission, directional scattering, solar radiance and horizon continuity.

For a standalone check, `mod.rs` is also a Rust 2024 test crate. Use
`rustc --edition=2024 --test --crate-name cairn_atmosphere` with the existing
`naga`, `wgpu` and `pollster` rlibs supplied through `--extern` and their
dependency paths via `-L dependency=...`. Run the resulting executable with
`--include-ignored --test-threads=1` for the GPU test. No declaration in
the host or Cargo manifest change is required for this check.
