# Experimental diffuse transport and directional shadows

Two independent WGSL extensions for Cairn's forward path. This directory has no
registration side effects. The integrator owns the module declaration, shader
composition, scene snapshots and render pipeline. Everything here uses existing
cairn-render dependencies. All radiance, reflectance and light colors are linear.

## Directional shadows

Append `experimental_transport::SUN_WGSL` to the existing forward WGSL. It reuses
`shadow_map` and `shadow_sampler` at group 1, bindings 0 and 1, a Depth32Float
orthographic map cleared to 1 with linear LessEqual comparison. No new resources
or render passes are needed. The current 2048² map covers 28 by 28 world units,
with a depth span of 47. The shader extracts the actual scales from the matrix.

For an enabled sun use the following at the current direct-shadow site in
`fs_main`. The existing `dx` and `dy` are world position derivatives taken before
divergent branches. Keep the existing direct GGX shading and reflection path.

```wgsl
let shadow = transport_sun_shadow(
    in.light_clip_pos, camera.light_view_proj, cross(dx, dy), 0.017453293
);
```

Use this as the direct visibility for mapped casters. Combining it with a second
box-proxy shadow via min can overwrite the penumbra. Preserve the old branch
for the disabled variant. A proxy fallback outside the map needs separate
coverage handling. Pass the same angular radius in radians to the probe baker.
The example uses a 1° radius for a wider diagnostic penumbra. Try 0.00465 for a
clear-sun look. A zero radius uses just the central hardware comparison.

The blocker search aggregates five bilinear footprints, including the center.
Each texel is classified before interpolation. Receiver-plane correction uses
the geometric plane and a texel-scaled bias. The filter radius in world units
is the mean blocker-to-receiver distance along the light times tan(radius).
Opposite disk samples share a fixed light-space pattern with no temporal seed.
The worst case costs 20 depth loads and 17 hardware comparison samples. Lit
and contact regions skip the 16 outer comparisons. The radius caps at 12 texels.
Sparse searches can miss thin casters. Coverage fades at the map boundary.
A moving orthographic projection still needs texel snapping by its owner.
Perspective and reversed-Z light projections require different depth math.

## Diffuse probes

Append `experimental_transport::WGSL` to the forward shader. Add
`experimental_transport::layout_entry()` to the forward shadow bind group layout
and the buffer below at `BINDING`. Existing AO stays at group 3, binding 0.
Use a shader and layout without the extension on devices lacking fragment
storage buffers. An empty grid can stay bound while baking.

```rust
use crate::experimental_transport::{self as transport, Grid, Quality, StaticSceneTransport, Sun};
use glam::{UVec3, Vec3};

// Once per grid, with half-cell padding around the area of interest.
let grid = Grid::for_device(device, Vec3::new(-7.5, -1.5, -7.5), 1.0, UVec3::new(16, 8, 16))?;
let mut cache = StaticSceneTransport::new(grid, Quality::Preview);
let probes = cache.grid().create_buffer(device, queue);
let entry = wgpu::BindGroupEntry {
    binding: transport::BINDING,
    resource: probes.as_entire_binding(),
};

// On snapshot or lighting changes. Repeating the same key is a no-op.
// build_world_triangles is a lazy FnOnce() -> Option<Vec<transport::Triangle>>.
let sun = Sun {
    direction: -Vec3::from_slice(&camera.sun_dir),
    irradiance: Vec3::from_slice(&camera.sun_color),
    radius: 0.017453293,
};
cache.sync(scene_revision, sky_radiance, Some(sun), build_world_triangles)?;

// Call once per tick, even after invalidation. Upload before rendering.
let dirty = cache.tick(2)?;
cache.grid().upload(queue, &probes, dirty)?;
```

Use the following diffuse term instead of the old ambient calculation. The
fallback has no AO applied yet. Keep the existing specular response and direct
lights. Apply albedo, diffuse metalness and the material/contact AO product
once. The volume already contains sky and reflected sunlight.

```wgsl
let fallback = compute_shadow_ambient(
    camera.ambient_color.rgb, sky_fill, shadow, ndotl, hemi, 1.0
);
let ambient = transport_diffuse(in.world_pos, geo_n, n, fallback) * mat_ao * contact_ao;
var lit = sunlight + base_color * ambient * (1.0 - metallic) + ibl_spec;
```

### Geometry and invalidation

- Supply opaque world-space triangles with counterclockwise front faces.
  Transform positions using each instance's model matrix and swap winding for
  negative determinants. Use `Triangle::new([a,b,c], diffuse, emission)` and
  skip degenerates. Include diffuse reflectance after metalness. Backfaces
  occlude but emit no light. A pair of opposite backface hits estimates whether
  a probe is inside a closed solid. Avoid placing probes right on surfaces.
- Increment the revision for geometry, transform, visibility, reflectance or
  emission changes. An unavailable snapshot returns None and preserves the
  previous cache. Some(empty) means unobstructed sky. Sky or sun changes reuse
  the BVH. Pass None for a disabled sun. Camera motion requires no rebake.
- `tick(n)` processes at most n probes. A finished cache returns an empty range.
  The first upload after a **geometry** revision clears old visibility and
  irradiance, even for `tick(0)`. BVH construction/upload are outside the ray budget.
  **Sky/sun** edits instead retain the last valid lighting and roll forward from
  the current cell. With a continuously moving sun, different probes therefore
  represent slightly different times; this is not instantaneous global relighting.
  Once the light stops changing, one traversal converges to the current lighting.
  Full-grid screenshot budgets refresh the complete solution in one call.
- CPU regression: `cargo test -p cairn-render --lib rolling_room` exercises the
  actual cache used by the forward renderer on an open room with red and green
  walls, a changing sun, a two-probe update budget and a fresh full-bake reference.
  It measures probe coverage and radiance, not GPU frame time or final pixels.
- Visual regression: `cargo run --offline -p cairn-render --example rolling_gi_room -- <new.png>` renders frame 50 of a fixed sun sweep in a red/green room through Cairn's normal forward path, with two probes per frame, 100 probes, one fixed camera and exposure, and no temporal or screen-space reflections. The final image is a GPU readback, not a fully converged offline screenshot. Pass a new file path; the example refuses to replace an existing capture.
- Fixed-volume GI resolution: `SceneRenderer::set_local_diffuse_spacing(1.0)`
  opts into finer local probes. Existing projects default to 2 m. The existing
  512-probe storage cap and two-record interactive update budget remain fixed;
  large volumes coarsen automatically and paged GI is unaffected. A denser mesh
  of probes is more spatially detailed but may require more frames to converge.
  Compare `rolling_gi_room -- <new.png> shaded --settled` with
  `rolling_gi_room -- <new.png> shaded --settled --fine` under the same frozen sun.
  Passing `gi` or `sun` instead of `shaded` reads the real diffuse indirect or
  directional visibility diagnostic.
- **Optional first-hit diffuse sky reflection**, default OFF:
  `SceneRenderer::set_local_diffuse_sky_bounce(true)` enables one precomputed,
  cosine-weighted auxiliary ray per primary front-facing, non-black diffuse hit.
  It adds the reflected environment term excluding the solar disk; misses
  still sample sky exactly once and direct sunlight is unchanged. For zero sky
  radiance no extra visibility query is issued. This is not recursive
  multibounce transport or a change to the path's GPU probe layout. The 2-probe
  interactive budget and fixed storage cap remain, but the CPU cost per
  record increases when enabled. Toggle edits clear the old lighting without
  rebuilding scene triangles. Streamed pages retain their existing defaults.
  Compare identical `rolling_gi_room -- <new.png> shaded --settled --sky-only`
  and `rolling_gi_room -- <new.png> shaded --settled --sky-only --sky-bounce`.
- The adapter accepts a constant sky without the sun disk. For directional skies,
  texture-dependent hits or a different acceleration structure, use `Grid::update`
  with `TriangleScene::new(triangles, sky_fn)` or implement `Scene` directly.

### Resource contract

Group 1, binding 2, fragment read-only storage, whole buffer, no dynamic offset.
The wgpu buffer uses STORAGE | COPY_DST. Offsets and strides are in bytes.

| Offset | Type | Meaning |
| ---: | --- | --- |
| 0 | vec4f | First probe world XYZ and positive uniform spacing |
| 16 | vec4u | XYZ counts, each at least 2, and product |
| 32 + 352 i | 6 vec4f | E/π RGB for +X, −X, +Y, −Y, +Z, −Z. First W indicates validity |
| 128 + 352 i | 64 u32 | 8×8 octahedral depth. Low/high UNORM16 store mean and standard deviation |

Index `i = x + nx * (y + ny * z)`. Depth statistics use
`min(hit_distance / (2 * step), 1)`, with misses at 1. A 16×8×16 grid needs
720,928 bytes on GPU plus CPU storage. Changing grid geometry requires a new
buffer and bind group. The scene BVH is CPU-only.

Each probe integrates deterministic octahedral strata with solid-angle weights.
The cosine-normalized ambient cube preserves constant incident radiance. Hits
contribute emission plus one diffuse sun bounce with projected-disk visibility.
Preview uses 256 primary rays and up to 4 shadow rays per front hit. Fine uses
1,024 and up to 12. Sky, point-light interreflection, specular paths and dynamic
objects have distinct limitations. Only sky misses, emitters and one diffuse
sun bounce enter this cache.

At shading time eight trilinear neighbors use squared normal components for the
cube and geometry-normal bias for visibility. Four seam-corrected depth taps per
probe estimate a cubed one-sided Chebyshev bound. Filtering probabilities avoids
variance inflation between neighboring depths. Very low visible mass fades to
darkness. Invalid probes and the outer half cell fade to fallback. Valid black
probes stay black. Thin walls and highly directional emitters can still alias.

## Validation

The module was compiled directly with Rust 2024, one codegen unit and cached
workspace libraries, then run single-threaded including both ignored GPU tests.
After registration use the normal cairn-render test harness with a filter for
`experimental_transport`. `--include-ignored --test-threads=1 --nocapture`
also runs the headless checks. Set `CAIRN_TRANSPORT_PREVIEW` to an existing
output directory to write the two PNGs. Leave it unset for numerical tests.

The comparison uses Cairn's unit cube, actual vs_shadow, vs_main and fs_main,
an isolated wgpu pipeline, an orthographic camera and three posts over a floor.
The test replaces only the shadow call in memory. Both versions disable contact
AO and box proxies to isolate the filter. Refresh the baseline fixture when the
forward call site, resources or camera layout change. The red-channel 10–90%
transition in the 1024×640 test measured 20/20 pixels near/far with the original
PCSS and 3/9 with the new one. Moving the camera back 25% at the same scale
preserved 3/9. These results cover one controlled scene. Editor integration,
moving-scene quality and frame-time impact remain unmeasured.
