# Amazon Lumberyard Bistro

The exterior of the Bistro as a renderer benchmark: 2.83 million triangles and 132 materials.
The model is not part of this repository.

1. Download `Bistro_v5_2.zip` from <https://developer.nvidia.com/orca/amazon-lumberyard-bistro>
   and unpack it.
2. Convert it with Blender and the script `convert.py`. Its header lists the arguments. The result
   is `local/exterior.glb`.
3. Build the simplified model for bounced light:
   `blender --background --factory-startup --python proxy.py`. The result is `local/gi_proxy.glb`.
4. Render and measure:

   ```
   cargo run --release -p cairn-render --example vista -- examples/bistro/bistro.cairn bistro.png --size 1920x1080 --warmup 1000 --frames 60
   ```

   The warm-up lets all light probes finish. Add `--upscale CuNNy-fast-SOFT.glsl` to render at half
   resolution and upscale.

`reference.py` renders the same view with Blender Cycles and the tone curve of the engine.

## Results

GeForce GTX 1650, 1920x1080, median of 60 frames:

| Setting | Frame time |
| --- | --- |
| Full quality with bounced light and reflection probes | 33.2 ms |
| 960x540, upscaled with CuNNy fast | 21.3 ms |
| 960x540 | 20.9 ms |

Path tracing of the same view with 128 samples per pixel takes 124 s, including loading. Blender
Cycles takes 231 s for 64 samples on the same GPU. Add `--mode "Path traced" --samples 128` to the
command above.

## License

Amazon Lumberyard Bistro, Open Research Content Archive (ORCA), Amazon Lumberyard, July 2017,
<http://developer.nvidia.com/orca/amazon-lumberyard-bistro>. CC BY 4.0. The scripts change the
format, the texture sizes and the window glass.
