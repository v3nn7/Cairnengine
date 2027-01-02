# Render Debugger

In Cairn Editor, choose **View > Render Debugger** (or launch with `--workspace render-debugger`). Select a mode and inspect the same viewport; **Shaded** restores normal rendering. The existing viewport shading button still cycles modes. Selecting a mode changes editor state only, not the project's scene, materials or build profile.

| Surface view | Signal from the active forward shader | Reading |
| --- | --- | --- |
| Normals | Final world-space shading normal (including the normal map) | XYZ becomes RGB using N * 0.5 + 0.5. |
| View depth | Distance along the optical axis, in scene units, for the visible opaque surface | Display-linear intensity Z / (Z + 10); a depth of ten units gives half intensity. Perspective and orthographic cameras use the same scale. |
| Diffuse GI | The diffuse indirect term actually added to lighting: surface base color, ambient/probe solution, occlusion and nonmetal fraction | No sun, punctual lights, specular or fog. Component-wise L / (1 + L) compresses HDR for display. If a probe solution is not active, the panel explicitly identifies the ambient fallback. |
| Sun visibility | Visibility used by the direct sun shadow receiver | White = visible, black = occluded. This is not a shadow-atlas preview, local shadow or N dot L. |

Uncovered pixels are black; cosmetic sky, atmospheric post-processing and editor grid do not obscure the diagnostic outputs. Transparent effects are not part of this opaque-surface view. MCP screenshot modes include `normals`, `depth`, `indirect_diffuse`, `sun_visibility` and `path_traced`. See [path tracing](PATH-TRACING.md) for the last one.

The timing panel displays the directional shadow pass and main opaque pass, with latest and exponential moving-average durations. Values refresh at most four times per second while open. Hardware timestamps are used where supported. Otherwise **CPU encode time** measures host recording work only; it is not GPU time. Missing samples are shown as pending, not zero. The measured passes do not represent total frame time.

Opt-in pixel smoke test: `cargo test -p cairn-render --lib debugger_surface_pixels -- --ignored --nocapture`. To retain its PNG readbacks, set `CAIRN_DEBUGGER_CAPTURE_DIR` to an output directory.
