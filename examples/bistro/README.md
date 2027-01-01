# Amazon Lumberyard Bistro

The street and the rooms of the Bistro as a renderer benchmark: 4.1 million triangles and 199
materials. The rooms have 14 lamps and show through the windows of the café.
The model is not part of this repository.

1. Download `Bistro_v5_2.zip` from <https://developer.nvidia.com/orca/amazon-lumberyard-bistro>
   and unpack it.
2. Convert it with Blender and the script `convert.py`, once with `exterior` and once with
   `interior` as the last argument. Its header lists the arguments. Put both results,
   `exterior.glb` and `interior.glb`, into `local`.
3. Build the simplified model for bounced light:
   `blender --background --factory-startup --python proxy.py`. The result is `local/gi_proxy.glb`.
4. Render and measure:

   ```
   cargo run --release -p cairn-render --example vista -- examples/bistro/bistro.cairn bistro.png --size 1920x1080 --warmup 1000 --frames 60
   ```

   The warm-up lets all light probes finish. Add `--upscale CuNNy-fast-SOFT.glsl` to render at half
   resolution and upscale.

Add `--eye 3.7,2.51,-2.48 --look 10,2.28,-3.2` to see the rooms. In the editor, use the camera
"Inside the cafe".

`reference.py` renders the same view with Blender Cycles and the tone curve of the engine.

## Results

GeForce GTX 1650, 1920x1080, median frame time. Other programs used the GPU during these
measurements, so the values are upper bounds:

| Setting | Frame time |
| --- | --- |
| Street, full quality with bounced light and reflection probes | 44 ms |
| Street without the rooms and lamps | 34 ms |
| Inside the café, full quality | 42 ms |
| Street at 960x540, upscaled with CuNNy fast | 28 ms |
| Street at 960x540 | 26 ms |

Measured with the street only: path tracing of the same view with 128 samples per pixel takes 124 s, including loading. Blender
Cycles takes 231 s for 64 samples on the same GPU. Add `--mode "Path traced" --samples 128` to the
command above.

## License

Amazon Lumberyard Bistro, Open Research Content Archive (ORCA), Amazon Lumberyard, July 2017,
<http://developer.nvidia.com/orca/amazon-lumberyard-bistro>. CC BY 4.0. The scripts change the
format, the texture sizes and the window glass.
