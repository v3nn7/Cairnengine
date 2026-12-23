# Cairn filmic resolve and spatial AA

The module is standalone until the renderer wires it in. It uses the existing wgpu 30 and bytemuck dependencies. A single full-screen draw maps the scene and filters it before presentation.

## Integration contract

1. Declare `pub mod experimental_postfx;` in the render crate. Store a `PostFx::new(device, target_format)` in `SceneRenderer`. Recreate it if the device or final view format changes.
2. Use `experimental_postfx::SCENE_FORMAT` (`Rgba16Float`) for the sky and forward color pipelines. Keep the existing depth and shadow formats. Keep the editor grid pipeline on the **final** view format.
3. Choose the input convention below. In `render_to_view_with_mode`, draw the sky and meshes to the view returned by `prepare`. Use a full-size single-sampled view, clear it every frame and store both color and depth.
4. End that pass before `encode`. Use the original `color_view` for the destination. The grid can then use a separate pass with `Load` on the destination and the original scene depth. Composite UI last. No extra submission is needed.

```rust,ignore
use crate::experimental_postfx::Settings;

// For the existing sky.wgsl and shader.wgsl with their inline curves.
let settings = match shading_mode {
    ShadingMode::Shaded => Settings::default(),
    _ => Settings::BYPASS,
};
let scene_view = self.post_fx.prepare(device, width, height, settings);
// Use scene_view for the 3D pass, ending it before the call below.
self.post_fx.encode(encoder, color_view);
```

### Input conventions

| Scene attachment content | Settings | Result |
| --- | --- | --- |
| Current sky and mesh outputs after their inline curves | `Settings::default()` | Spatial AA in display-linear RGB |
| Scene-linear HDR sky and meshes before their curves | `Settings::filmic(exposure_ev)` | Exposure, filmic mapping, spatial AA |
| Display-linear debug colors, wireframe, normals or unlit albedo | `Settings::BYPASS` | Copy with the correct display transfer |

To enable HDR for shaded views, change the shaded arm above to `Settings::filmic(0.0)` and **in the same change** bypass the final inline mapping in both scene shaders for that mode. Immediately before their existing `let mapped` lines use the following guards, one in each file.

```wgsl
// shader.wgsl, after fog and debug branches
if camera.debug_flags.x < 0.5 { return vec4f(final_rgb, 1.0); }
```

```wgsl
// sky.wgsl, after the sun contribution
if camera.debug_flags.x < 0.5 { return vec4f(sky, 1.0); }
```

These guards assume all shaded draws using those shaders go through this resolve. If a direct-to-surface path remains, gate the raw HDR outputs on that path's actual resolve selection too. Any HDR bloom must be combined before the resolve. The exposure control accepts manual EV stops, for example from `PostProcessSettings.exposure_ev`. Set `aa = 0.0` on filmic settings to retain the curve while disabling filtering.

## Color and filter behavior

- Input is finite, linear Rec.709 RGB from an opaque scene. Center alpha passes through unchanged. Both input conventions require linear values, with no prior sRGB encoding.
- The HDR branch applies a gain of `2^EV` with EV clamped to ±16. A luminance curve `F(y) = y(y + 0.04) / (y(y + 0.25) + 0.071)` maps 18% gray to about 0.267. It rolls highlights toward white. A soft knee compresses chroma toward gray at constant mapped luminance to avoid hard channel clipping. This is a custom fit.
- The shader detects edges using the square root of mapped luminance. It mixes linear RGB along the local tangent, with limited suppression for isolated impulses and alternating pixels. The filter uses only the current frame. It cannot recover missing geometry or guarantee stability in motion. Keep texture mips and material filtering enabled.
- The preferred `Rgba8UnormSrgb` and `Bgra8UnormSrgb` views encode on write. Plain RGBA8/BGRA8 UNORM destinations are assumed to be SDR presentation buffers and get explicit sRGB encoding in WGSL. Float destinations keep display-linear output. Use the base mip at the same size as the input.
- One cached attachment costs 8 bytes per pixel. There are 1, 5 or 9 input loads per fragment depending on AA and contrast. Each sampled HDR texel is mapped before blending. Resizing replaces the attachment. Changing settings updates the uniform and bind group without reallocating the image.

## Verification

The module includes Naga validation and uniform tests. The opt-in `headless_resolve` test renders synthetic 1×1, 10×1 and 9×9 textures, reads them back and checks both sRGB paths, the exposure ramp, highlight hue order, axis and diagonal edges, a thin stroke, isolated detail, alternating pixels and a cut to black.

Once the module is declared, the focused commands are `cargo test -j1 -p cairn-render --lib experimental_postfx` and `cargo test -j1 -p cairn-render --lib experimental_postfx::tests::headless_resolve -- --ignored --nocapture`. The latter requires a headless wgpu adapter. These checks do not measure frame cost or visual quality in a production scene.
