# Neural network ambient occlusion

`nnao.wgsl` is a WGSL port of the NNAO inference shader from
[simeonradivoev/NNAO](https://github.com/simeonradivoev/NNAO) (commit `1bfa103`, MIT, see `LICENSE`).
The four filter images are unmodified copies from the same repository. The method, the
network and its weights come from Daniel Holden's
[Neural Network Ambient Occlusion](https://theorangeduck.com/page/neural-network-ambient-occlusion)
(SIGGRAPH Asia 2016).

The pass uses the same half-resolution depth and normals as Cairn's horizon occlusion and writes
the same signal, so the lighting does not change. Differences from the Unity version:

- positions and normals come from Cairn's world-space prepass,
- the spiral is rotated in a fixed 4x4 pattern and filtered by a 4x4 depth-aware box, so no
  temporal history is needed and still images are reproducible,
- samples outside the image or on the sky contribute nothing.

It needs no compute shaders, storage textures or tensor hardware: two fragment passes.
