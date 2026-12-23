# Local animation layers

Mount this module **inside `cairn-scene/src/skeleton.rs`** so it can reuse the
private rig traversal, node index and validated `SkinSampler` channels.

```rust
#[path = "next_26_animation_layers/mod.rs"]
pub mod next_26_animation_layers;
```

Optionally re-export with `pub use skeleton::next_26_animation_layers;` in
`lib.rs`. In `impl SkinSampler<'_>`, keep the existing entry point and move
its body to the new method. The two insertions are shown below.

```diff
 pub fn sample_at(&mut self, time: f32) -> Result<&[Mat4]> {
+    self.sample_layered_at(time, &[])
+}
+pub fn sample_layered_at(&mut self, time: f32,
+    layers: &[next_26_animation_layers::Layer<'_>]) -> Result<&[Mat4]> {
+    let stack = next_26_animation_layers::LayerStack::new(self.rig, layers)?;
     ensure!(time.is_finite(), "invalid clip time");
@@ after sampling all local TRS channels in the traversal loop
+    if !layers.is_empty() {
+        tr = stack.compose_index(i, tr)?;
+    }
     let local = tr.to_matrix();
```

Bind each clip with `rig.bind_clip` on the **same rig instance**. Use the base
sampler (or #24 `BlendPose::timeline()` at zero) as the receiver. Pass only
overlays, bottom to top. Advance the animator once, resolve its states externally
and use `Layer::from_animator` for each overlay. Explicit `Sample::at` clamps
time. The animator adapter also wraps looping clips for reverse playback.
Keep the original parent multiplication, then optional IK (#25), then the
original mesh inverse and joint palette. Publish only successful samples.

- `BoneMask::set_branch` includes helpers and descendants. `set` edits one ID.
  Finite weights clamp to [0, 1]. The effective weight is layer × mask.
  Missing channels and zero weights leave lower layers untouched.
- `Override` uses linear translation/scale and shortest-arc quaternion slerp.
  `AdditiveRest` uses rest as reference. `Additive(Sample)` uses a reference
  frame with rest fallback. Deltas are T − Tref, inverse(Rref) × R and S / Sref.
  Postmultiply the weighted rotation. A zero reference axis permits only an
  unchanged zero sample. An excluded child inherits its parent's motion.
- For standalone `LayerStack::compose_locals` or `GpuLayers::prepare`, include
  the base as the first override. Both start from rest in rig node order.
  GPU group 0 binds the exact populated byte ranges of `locals` (0, read/write,
  48 bytes/node) and `operations` (1, read, 64 bytes/node/layer). Skip empty
  operations. Dispatch `COMPOSE_WGSL` entry `compose_locals` with
  `(ceil(nodes / 64), 1, 1)`. The result is local TRS before hierarchy evaluation.
  Use a single composition path per frame. CPU checks each intermediate result
  for overflow. The optional compute pass assumes representable intermediates.
