# Post-process volumes

In the editor create an empty GameObject at the intended center, select it, then use **Component → Post Process Volume** (or search Add Component). Edit and save the scene. The inspector previews the active camera's weight; it offers global, world-axis box and sphere volumes, priority, weight and outside fade distance. Position (including parent motion) places the volume; rotation and scale do not change its explicit world-unit shape. For a strict edge choose blend distance zero.

The shaded forward view evaluates volume settings each frame using the actual camera; both editor and player use the same path. Lower priorities blend first; globals precede locals at equal priority, then ascending stable entity ID breaks ties. Each active layer interpolates over the previous layer by its clamped weight and linear outside falloff. Outside all volumes, original exposure, global renderer options and legacy Bloom marker behavior are preserved. Volume evaluation itself adds no scene pass. An active nonzero vignette uses one fullscreen RGB multiplier after tone mapping; it needs no sampled scene texture or auxiliary target, preserves alpha, and is bypassed before editor grid/UI. On sRGB/float targets the multiply is linear; manual-sRGB UNORM targets use an approximate power-law factor. HDR bloom retains its existing device and memory-budget checks. Auto exposure still operates on scene radiance using the resolved EV as compensation.

For the whole scene use **GameObject > Post-processing (whole scene)**, or **Edit look and presets** in the Lighting tab. Both open the scene's global volume and add one if there is none.

The presets Neutral, Cinematic, Vivid, Sunset, Night, Dream, Old film and Noir set every effect at once except focus distance and sharp range. Adjust them freely afterwards; Undo brings the previous look back.

Every field in the inspector is live:

| Group | Effects |
| --- | --- |
| Exposure and tone | Exposure compensation, auto exposure, tone curve (Filmic, ACES, Reinhard, AgX, Neutral) |
| Color grading | Temperature, tint, saturation, contrast, hue shift, lift, gamma, gain, color filter |
| Bloom and flare | HDR bloom strength, threshold and spread, sun lens flare |
| Depth of field | Blur strength, focus distance, sharp range |
| Lens and film | Camera motion blur, vignette, chromatic aberration, lens distortion, film grain, sharpen, ambient occlusion, optional neural ambient occlusion (NNAO) |

New fields are neutral by default, so older scenes keep their look. The scene markers Bloom, Auto Exposure, Contrast Sharpen and Lens Flare still work; a marker and a volume can both turn an effect on. The tone curve and auto exposure switch at half weight, everything else blends. Debug shading is unaffected.

**Post FX** in the viewport toolbar turns volumes off in the Scene view only. Lens distortion bends the picture but not the gizmos drawn over it, so turn it off there while placing objects precisely.

Limits: motion blur follows the camera, not moving objects. Depth of field uses opaque depth, so transparent surfaces blur with what is behind them. Depth of field, motion blur and the lens effects each add one full-screen pass while active; screenshots saved by the renderer have no motion blur and a fixed grain pattern.

For a real rendered check, build/run `cargo run -p cairn-render --example post_volume_demo -- <output-directory>`. The camera and geometry stay fixed. Only authored volumes change: original view, global dark grade, a local lighter grade, then local volume moved outside the camera to observe fallback. The example checks mean display luminance, vignette center/edge changes at global/local/intermediate weights and exact restoration after leaving the volume; it returns an error if the renderer does not apply the profiles.
