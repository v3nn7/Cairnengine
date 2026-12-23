# Scene lighting and water

The shaded forward path writes scene-linear HDR, then resolves exposure, filmic tone and spatial AA once. Unlit, normal and wireframe modes are diagnostic. Dry scenes do not acquire a water plane.

- `Water`: one visible horizontal marker; translation sets the centre and water height, XZ scale the footprint in metres. The renderer selects a smaller wind-wave spectrum for small sheltered patches. Opaque depth controls the shallow-water transition, background rejection, refraction and extinction. This is above-water optical rendering, not fluid simulation. Above the patch, a reflected camera draws sky and opaque geometry at half resolution (long edge capped at 768 px); geometry below the water plane is clipped. The sky remains the fallback outside its image. This is not a simulation, does not render underwater mirrors, and does not recursively reflect other water.
- `wet-rock`: an explicit material route for native, nonmetallic geometry. No automatic reinterpretation of imported alpha-masked leaves, metal, or whole glTF models.
- `IrradianceVolume`: one visible non-rendering marker whose transformed box bounds a local diffuse-transport cache. The Player samples the actual static scene triangles, including imported glTF geometry; dynamic bodies are excluded. Sky fill and one directional light are supported. Areas outside the volume, incomplete cells, invalid scenes and unsupported devices use the existing ambient lighting. The default blend is intentionally 28% to avoid a murky cast; use `set_local_diffuse_strength` to adjust or disable it. Budget two probes per interactive frame, at most 512 probes. A still explicitly finishes the small bake. This is static, local, one-bounce indirect diffuse, not unrestricted dynamic GI.
- Sun shadow penumbra depends on blocker distance and angular light radius; `set_sun_angular_radius` takes the half-angle in degrees. Half-resolution screen-space contact occlusion applies only to indirect light. Atmospheric extinction and in-scatter use world-space distance and height, and the water reflection uses the same sky without adding a second solar disc.

- Shaded forward rendering can capture opaque surfaces for SSR on devices supporting four RGBA16Float attachments. Traced screen color replaces the reflected-environment term with a roughness-dependent spatial filter; hidden/offscreen geometry falls back to the environment. This is not hardware ray tracing or temporal reprojection. Water retains its separate transparent pass.

For a reproducible Tidal Court still, run:

```powershell
cargo run --offline --locked -p cairn-app -- --project examples/tidal-court --screenshot target/tidal-court.png
```

Stills default to wave time zero. Override with `SceneRenderer::set_water_time(Some(seconds))`; live play stays animated. The wet-rock control scene is `examples/natural-materials`.


## Advanced authored views

- `ReflectionProbe`: a visible, non-rendering scene marker. Its oriented extent is fitted to a world AABB (scale is the full extent); its origin is the capture point. Keep it inside the volume and above the floor. A maximum of two probes each render six 128-pixel HDR faces with actual static geometry and sky. The cached GGX mip chain supplies a parallax-corrected fallback where SSR cannot see the object. A moved static mesh or changed light invalidates the cache. Moving characters are not in stationary probes. Box-projection is an approximation, not per-pixel ray tracing.
- `CloudLayer`: a non-rendering marker enables optical single-scattering cumulus; untagged scenes have clear skies. Cloud shadows on terrain and 3D cloud reflections are not implemented. Static probe captures exclude clouds.
- The first directional light uses up to four camera-fitted atlas cascades; the first four visible local lights can cast point/spot shadows with budgeted tile refresh. An incomplete point cubemap stays unshadowed instead of showing stale faces. Softness derives from emitter size, not a uniform screen blur.
- In continuous opaque, grid-free views temporal AA resolves with stable entity IDs and rigid-motion vectors. Water/cloud scenes and skinned characters use spatial AA until transparent/deforming motion can be tracked correctly. Still captures have deterministic time and do not pretend to be temporally converged.
- `Skinned`: mark a mesh entity that references a self-contained glTF 2.0 GLB with a single skinned mesh node. The first animation loops. The CPU supplies a mesh-local joint palette; the GPU generates shared shadow/colour vertex streams for each pose, applying the animated mesh world transform exactly once. Unsupported assets retain the original static path. Skeletal characters do not cast stale static diffuse/probe silhouettes.

The original `examples/coastal-windsock` has three articulated joints. The `examples/stone-reflections` gallery compares nickel panels at perceptual roughness 0.055, 0.31 and 0.56. A high striped signal is designed to leave the main camera when looking down. The probe, not SSR, is what can show off-screen static geometry.

To compare the same camera using the production renderer without booting unrelated subsystems:

```text
cargo run -p cairn-render --example player_optics -- examples/stone-reflections/gallery.cairn reflection.png --pitch=-28
cargo run -p cairn-render --example player_optics -- examples/coastal-windsock/windsock.cairn pose.png --time=0.6
```

### Authored lighting and surface detail

The optional non-rendering markers `AutoExposure`, `Bloom` and `VolumetricLights` enable GPU metering before glow, a bounded HDR bloom before the single display resolve, and local lamp scattering in mist. The mist samples the same local shadow atlas as opaque surfaces when available. These features do not add light to scenes without the corresponding marker. The example `examples/lantern-passage` uses the original tidal-court mesh and shows two local lamps, a printed quay and the water.

Opaque compact decals are selected by `Decal.BootLeft`, `Decal.BootRight`, `Decal.Mud`, or `Decal.Wear`. The projector's local +Z points towards the receiving surface normal; XYZ scale is the complete extent of its oriented box. The group reuses the contact signal; the full forward lighting path operates on modified albedo, normals and material roughness instead of adding a flat overlay. Sky and water do not receive these decals; secondary reflection cameras currently see the unstamped geometry.

The public opaque-pass timing distinguishes GPU timestamp duration from host encoding fallback; neither is the full frame time. Headless captures retain a byte-limited color-attachment pool gated by actual queue completion. Mapped readback buffers and depth inputs that other passes retain do not enter the pool.

### Reflections, larger scenes, and authored surfaces

A horizontal non-rendering `PlanarMirror` marker defines the full footprint in X/Z and the surface height in Y. The actual mesh must meet the plane; the main depth buffer rejects occluders. Its color is specular reflectance and roughness controls the reflection filter. There is one mirrored camera per main view, with the water pass taking priority at a different surface height. Unmarked surfaces still use existing lighting and roughness-sensitive SSR/probes. `examples/signal-mirror` includes an offscreen signal board visible in the polished center plate and rougher control plates next to it.

With the selected native adapter configured, scenes with at least 128 instances may use the opaque indirect cull path; shadow casters remain available. Stable glTF meshes can use async, material-preserving index LODs. The display selects a dominant LOD with hysteresis; no claim of dithered cross-fade. Tagged non-rendering `SeaSpray` markers place bounded particle emitters in world space. Optional `shaders/sky.wgsl` updates the sky plus its SSR attachment variant atomically when project assets are refreshed; incomplete edits leave the previous pipelines active.

A mesh tagged `TerrainLayers` can use four project-owned PNG files in `materials/terrain/{grass,rock,sand,snow}.png`. All must be equal square power-of-two tiles up to 1024 px. RGB is sRGB albedo, alpha is linear relief; generated mip levels average linear light. Automatic coverage combines elevation, slope, and relief; edits to optional `layers.json` change the ramps after a project refresh. Ordinary glTF surfaces remain unchanged. Forward lighting and sun/local shadows apply to the layered receiver. The initial secondary-camera and decal paths still see its original material. This is a material route, not the terrain generator or an automatic photogrammetry system.

The optional non-rendering `TextureStreaming` scene marker switches eligible glTF materials to compact GPU mip tails. CPU camera/frustum demand selects mip detail; only a completed queue submission frees its predecessor's budget. Per-frame limits are 16 transfers and 16 MiB uploaded, with a 96 MiB resident cache plus 32 MiB overlap for replacement allocations. Decoded CPU mip data, upload staging and driver alignment are outside those numbers; maps with explicit non-mipmap samplers retain the original eager path. This is not sparse virtual texturing.

`StreamedIrradiance` pages diffuse probes around the camera: 9 visible pages, 12 m per page, 5󬊄 probes/page. Only two captures advance per interactive frame and invalid cells fall back to sky ambient. World/geometry/light revisions invalidate old radiance; cell stamping and triangle snapshots are local and static, not moving lights reflected indefinitely. Explicit one-shot inspection can finish 900 records. A scene with the old fixed `IrradianceVolume` takes precedence. For both paths the default diffuse blend is 0.28.

On imported opaque geometry with the `Foliage` tag, plants are compacted by mesh/material into 16 m cells. Wind is root-anchored, world-directional, and uses stable per-plant phases. Main HDR+SSR, contact normals and directional shadow cascades use the same wind sample. Local punctual shadows and secondary camera captures currently use the undeformed geometry. Temporal reprojection stays disabled on wind scenes until per-leaf motion vectors exist.
