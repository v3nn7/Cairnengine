# Path tracing

The view mode **Path traced** follows light from surface to surface instead of approximating it.
It needs no ray tracing hardware. Compute shaders with the default limits of WebGPU are enough.

## Use

- **Editor:** open the Render Debugger and choose **Path traced**. The panel shows the progress
  and has a slider for the number of bounces.
- **Screenshot tools:** the MCP screenshot mode is `path_traced`. It waits for 64 samples per
  pixel.
- **Code:** pass `ShadingMode::PathTraced` to `render_to_view_with_mode`, or to `render_to_png`
  after `set_path_samples` and `set_path_bounces`.
- **Command line:**

  ```
  cargo run --release -p cairn-render --example vista -- scene.cairn out.png --size 1920x1080 --mode "Path traced" --samples 128
  ```

While the camera moves, the view keeps its ordinary shading. When it stands still, the traced
picture takes over after two samples per pixel and keeps refining. A large scene takes several
seconds to prepare. That happens in the background.

## What it shows

- Sunlight with soft shadows, sky light, point and spot lights, and glowing materials
- Diffuse and glossy reflections of everything, including glass
- glTF materials with their textures, alpha cutouts, blending and thin translucent sheets

## Limits

- Scenes with a procedural forest keep ordinary shading. Trees, grass, water and rain are made on
  the GPU, and the tracer has no triangles for them.
- Skinned models stand in their rest pose. Terrain layers, decals, particles, clouds and light
  beams are missing.
- 3.3 million triangles are the limit.
- Textures are at most 1024 pixels wide, and 512 MiB in total.
- Two shortcuts keep the noise low: indirect light is clamped, and polished surfaces look rougher
  in reflections of rough ones.

## How it works

`path_tracer/world.rs` flattens the scene, `bvh.rs` builds a bounding volume hierarchy on all CPU
cores, and `trace.wgsl` traces as many rows per frame as the GPU manages in about 45 ms.
`display.wgsl` removes noise along surfaces. The filter fades out as samples arrive.
