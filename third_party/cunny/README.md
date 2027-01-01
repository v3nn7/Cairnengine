# CuNNy models

Unmodified shader files from [funnyplanter/CuNNy](https://github.com/funnyplanter/CuNNy), commit
`906031b`, folder `mpv/soft`. Copyright (c) 2024 funnyplanter, licensed under the GNU Lesser General
Public License, version 3 or later. `LICENSE` holds the LGPL and `COPYING.GPL3` the GPL it refers to.

These files are data that the engine reads at run time. They are not compiled into it and the
MPL-2.0 license of Cairn Engine does not cover them. You may replace or remove them. Without them
neural upscaling stays off and everything else works as before.

Cairn reads the convolution weights with its own parser (`crates/cairn-render/src/cunny/parse.rs`)
and runs them in its own compute shaders. Any file of the same form works, for example a `DS`
variant from the original repository. The larger models from `4x16` upwards use a different texture
layout and are rejected.

| Model | Use |
| --- | --- |
| `veryfast`, `faster` | Weak or integrated graphics |
| `fast` | Default |
| `2x12`, `3x12`, `4x12` | Better edges on faster cards |

Start the player with `--neural-upscale`, or `--neural-upscale=CuNNy-3x12-SOFT.glsl` for a certain
model. Project Settings has the same switch. A project can bring its own file in `upscalers/`.
