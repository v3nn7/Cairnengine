# Projected PBR decals for CairnEngine

This directory is an opt-in module for `cairn-render` (Rust 2024, wgpu and Naga 30).
The live renderer and its shader files are unchanged. The screenshot below comes
from a separate headless render.

![Wet mud on stone, mirrored boot prints on sandstone and scratches through paint](Cairn-PBR-decals-54.png)

## Renderer hookup

1. When integrating, expose `pub mod next_54_pbr_decals;` in the render crate.
   Keep `isolated.rs` out of the crate module tree.
2. In `SceneRenderer`, keep the regular forward pipeline for non-receivers.
   Build a second opaque pipeline with the same vertex formats, depth state and
   output format. Pass `crate::forward_source::source(transport.is_some())` to
   `forward_variant(&source)?` and use the resulting WGSL string. Both probe
   configurations are tested. On composition or validation failure retain the
   ordinary pipeline and report the error. Cache variants at pipeline creation.
3. Keep groups 0 (camera), 1 (shadows and optional transport) and 2 (glTF).
   For the new pipeline use `layout(device)` at group 3 in place of
   `contact.output`. The existing `ContactPass::binding()` returns a **bind
   group**. A future accessor inside `contact_visibility.rs` must expose
   `&self.targets.signal` as a `&wgpu::TextureView` to the renderer. Use that
   view to construct `DecalBinding`. Recreate the binding after the signal
   view is replaced on resize or after changing the map views.
4. Select the receiver pipeline for eligible opaque draws. Bind
   `pass.set_bind_group(3, &binding.group, &[])` in that pipeline. Restore
   `self.contact.binding()` on switching back. Leave sky, shadow, grid and
   contact prepasses alone. No depth copies or G-buffer attachments are needed.
5. Submit transforms in the same world space as `in.world_pos`. Cull per
   receiver or visible region using `DecalTransform::build_matrices()?.world_aabb()`.
   Update changed lists with `binding.update(queue, &items)?` before submission.
   Use distinct bindings for distinct lists in one submission. Each update
   replaces the list, including an empty one. Invalid lists leave the previous
   GPU contents intact.

A floor print with its long axis along local Y can be set up as follows.
The caller owns the layout and the signal view described above.

```rust,ignore
use crate::decal_system::DecalTransform;
use crate::next_54_pbr_decals::{DecalBinding, DecalMaps, Stamp};
use glam::Vec3;

let maps = DecalMaps::built_in(device, queue);
let floor = DecalTransform::from_normal(hit_position, Vec3::Y, Vec3::new(0.08, 0.17, 0.025));
let mut print = Stamp::BootPrint.project(floor);
print.mirror_u = right_foot;
print.descriptor.priority = 10;
print.descriptor.opacity = 0.85;
let binding = DecalBinding::new(device, &group3_layout, signal_view, &maps, &[print])?;
```

## Data contract

| Group 3 binding | Fragment input |
| --- | --- |
| 0 | Existing contact visibility and distance, unfiltered D2 `Rg16Float` |
| 1 | 10,256-byte uniform, 16-byte count header and 64 projectors of 160 bytes |
| 2 | `Rgba8UnormSrgb` D2 array, base color with straight linear coverage in A |
| 3 | `Rgba8Unorm` D2 array, tangent normal RGB, neutral (128, 128, 255) |
| 4 | `Rgba8Unorm` D2 array, ambient occlusion R, perceptual roughness G, metallic B |
| 5 | Clamp-to-edge filtering sampler with linear mip interpolation |

`DecalMaps::built_in` generates 256 × 256 mud, boot and wear layers with nine
alpha-weighted mip levels. Generate once per device. For authored maps use
`DecalMaps::new(&color, &normal, &orm)?` with matching dimensions, layer and
mip counts, single sampling and `TEXTURE_BINDING`. Select a slice via
`PbrDecal::new(descriptor, layer)`. Full layers use explicit position gradients.
Atlas subregions use the allocator's raw `uv_rect` at whole texel boundaries.
The shader clamps each axis to the outer texel centers and uses level zero to
avoid cross-tile bleed. Prefer full layers under minification.

Local +X and +Y point along U and V. Projection travels along -Z within the
oriented half-extents. For a rotated footprint, compose the projector rotation
with a local Z rotation. `mirror_u` reverses U and the corresponding normal
component. The geometric normal controls angle fading. The current shading
normal receives the detail, so a neutral map preserves existing relief.
The shader applies decals after the base normal and wet material route, before
direct and indirect lighting. The blend interpolates squared roughness and
applies a 0.04 perceptual floor. AO continues to affect indirect light.

`Alpha` blends all channels. `Multiply` multiplies albedo and blends normals
and ORM. `AlbedoOnly` and `NormalOnly` preserve all unrelated channels.
`Additive` returns an error because this material stage has no emission channel.
Tint and ORM multipliers are nonnegative. Opacity, edge fade and ORM opacity
are in [0, 1], normal strength is in [0, 16]. Higher priority layers apply
last and equal priorities retain input order.

Each fragment checks at most 64 volumes and samples up to three textures per
hit. Excess entries return an error. Thin projectors and receiver selection
limit transfer to nearby overlapping surfaces. The module has no scene
registration, persistence, collision emitter, automatic spatial index, geometry
displacement or occlusion test between projector and receiver.

## Isolated verification

From this directory, with the existing Cargo `target/debug/build/<crate>/<hash>`
cache layout, matching rustc, linker and Python 3.10 or newer, run

```powershell
python -B .\check_isolated.py
python -B .\check_isolated.py --gpu
python -B .\check_isolated.py --preview 55
```

The first command runs seven CPU and Naga tests. The second adds the two
offscreen tests. The last also writes a PNG with an unused numeric suffix.
The helper invokes rustc directly, never fetches dependencies, and stops if
the required prebuilt set is missing. It uses the actual sibling
`decal_system.rs`, `forward_source.rs` and `shader_check.rs`. A name filter
excludes their own tests. Build output is temporary within this directory.

On a GeForce GTX 1650 with Vulkan, all nine tests passed. The 16 × 24 probe
read back 384 finite RGBA32F samples across eight lists. It compares selected
pixels with the engine CPU projection and analytic material values, including
mirroring, normals, clipping, mip selection, ordering and empty updates.
The 1280 × 800 fixture calls `pbr_decals_apply` and the forward `direct_ggx`
from its own entry point. Comparing against the identical frame with an empty
batch, 101,271 / 49,655 / 68,461 pixels changed by more than three byte levels
in the left / middle / right thirds. This check does not run the scene loop.
