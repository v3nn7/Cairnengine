# Changelog

All notable changes to **Cairn Engine** will be documented in this file.

## [0.1.6] - 2027-01-01

### Assistant
- Added a built-in assistant. It runs Claude Code, Codex or OpenCode from your computer, with a choice of model, and builds models and changes the scene while you watch. A card shows the steps, a frame surrounds the object, and one undo takes a message back. See [the assistant](docs/AI-ASSISTANT.md).
- With a key from meshy.ai in the preferences the assistant can generate modular kit pieces of an exact size. The editor asks before it spends credits.

### Snow
- Added snow for whole scenes under **Lighting > Snow**: layers with real thickness on everything below the open sky, banks at walls, loaded boughs, frost on the windward side, and a surface with ridges, glitter and blue shade. It also covers forests and distant hills. See [snow](docs/SNOW.md).
- Objects and the player leave tracks in the snow through the new CairnPhysicsShader.
- Added the [winter cabin](examples/winter-cabin/README.md) example.

### Editor
- New look: flat grey panels with tab strips, blue selection, values with their names on the left, a tool column over the scene and one line for playback. The Inspector names and hides an object in its first line.
- Text can be pasted from and copied to other programs on Windows.
- The editor and the player open at once with a loading screen that shows the current step and the progress. Scenes load in the background.
- Models with many textures load about three times faster, because their images are decoded on several CPU cores.
- Block scripts have a new look: smooth shapes with shadows, clearer colors, category icons, and a preview of the place where dragged blocks will land. Long blocks in the palette show their end when the pointer is on them.

### Landscapes and night
- Added a highland landscape: a hillside meadow with long grass above a wooded gorge, a rock wall and distant hills with pastures. Choose **GameObject > Scene -> Highland meadow** or switch the landform in the Lighting panel. See the [example](examples/highland-meadow/README.md).
- Added night scenes with a street lamp in fog, headlights, a wet car and puddles. **GameObject > Scene -> Rainy night with a car** builds one in any project. See the [example](examples/rainy-night/README.md).
- Leaves and petals fall with the wind, react to lamps and settle on the ground and on objects. They are a component with a live inspector.
- Objects can be moved in rain and leaves: leaves drop from a roof that leaves, stay below a car that arrives and are swept along its edges. Raindrops stop at the object and burst on it. This also works for objects with a Rigidbody during Play.
- Rain wets every mesh: beads, running drops, a water film and puddles with true mirrored reflections and drop rings.
- Lamps light the surrounding woodland once more from the ground, cast shadows of objects onto the forest floor and light the falling rain.
- Forests flicker less: frames are now combined over time in forests and above water, and trees change between detail levels over a longer distance without visible grain. Fine grass reaches about 40 % further, and tree stands differ in tone.
- Tree crowns have dark insides and bright edges, asphalt shows its grain at a distance, and the beam of a street lamp leaves the whole lamp head.
- The Alder Vale, Highland meadow and Bistro examples use the AgX tone curve, which keeps skies and bright colors natural.
- A forest can have a level clearing without plants for roads and buildings.
- Trees bend from a fixed foot with a swing that depends on their size, and branches and leaf edges move separately.

### Rendering
- Added neural network ambient occlusion (NNAO) as an option in post-process volumes. It runs in two ordinary fragment passes.
- The desktop player can render at half resolution and enlarge the picture with a CuNNy network (`--neural-upscale` or Project Settings). The LGPL model files are separate from the engine.
- glTF: added emissive factors with `KHR_materials_emissive_strength`, `KHR_materials_diffuse_transmission` for leaves and paper, and double-sided materials. A texture on a second UV set no longer rejects the whole model.
- Scenes can set how much bounced light an irradiance volume adds (**Lighting > Bounce light**). Volumes hold up to 4096 probes instead of 512. An entity tagged `GiProxy` with a simplified model provides the geometry for bounced light in scenes above 120,000 triangles.
- Added path tracing as a view mode (**Render Debugger > Path traced**) for meshes, lamps, sun and sky. It runs on every GPU with compute shaders and refines while the view stands still. Procedural forests are not supported yet. See [path tracing](docs/PATH-TRACING.md).
- **Lighting > Clear air** removes the ground mist, which also greyed the shadows of towns and interiors.
- Scenes with bounced light draw their depth first and light only visible pixels. That saves a third of the frame time in the Bistro benchmark.
- Models get up to two simplified versions in the background and change between them gradually. This now includes models with hard edges and texture seams and up to a million triangles. The car of the night example drops from 183,000 to 98,000 triangles in the distance.
- Point and spot lights also light a scene through bounced light where an irradiance volume is present. Bounced light now includes four bounces instead of one and is traced on several CPU cores.
- Clear glass and liquids reflect at full strength with bright highlights and edges, while their body stays thin. This applies to glossy `alphaMode: BLEND` materials without a base color texture.
- A scene can have up to eight reflection probes instead of two. Captured reflections now follow the response of the material, so silver, varnish and glass look right indoors.
- Reflection probes are captured again when the bounced light is complete.
- Surfaces that bounced light leaves dark no longer reflect an open sky.
- Textures stay sharp at shallow angles through anisotropic filtering, and polished edges no longer sparkle.
- glTF alpha cutouts (`alphaMode: MASK`) are drawn with their holes. They cast sun shadows and contact shading of the same shape. Lamp shadows still use the whole surface.
- Large models keep more texture detail. The budget is 512 MiB instead of 256 MiB, and the import now uses what is left of it for the largest images.
- Added [Amazon Lumberyard Bistro](examples/bistro/README.md) with its street and its furnished rooms as a benchmark with conversion scripts and a path-traced reference. The model is a separate download.
- Added the `vista` example, which renders one still of a scene file and measures frame times.

### Changed behaviour
- Clear glass reflects more than before, and scenes with reflection probes or an irradiance volume look brighter in the shade.
- Imported models no longer get the bright edge tint that was meant for built-in cubes, so dark materials look darker.
- glTF models with emissive factors now glow and double-sided surfaces are visible from behind. Both were ignored before.
- Trees in existing forests sway further than before. Lower the wind to get the earlier motion.

### Compute kernels
- Optional compute kernels written in [Blood](https://blood-lang.org) speed up voxel terrain heights, glTF mipmaps, normal maps and the SPH fluid. Run `scripts/build-blood.ps1` or `scripts/build-blood.sh` to build them. Without the library the engine runs its Rust code as before. See `crates/cairn-blood/README.md`.

## [0.1.5] - 2026-12-30

### Forests and lighting
- Create a forest landscape in the editor and adjust the terrain, tree density, undergrowth, river, rain and wind. Existing scenes keep their current settings until a forest is added.
- Explore the [Alder Vale example](examples/alder-vale/README.md) with three tree families, layered grass, ferns, flowering shrubs and distant hills. The walking controller follows the terrain and checks nearby trunks.
- Added wind-driven foliage, cloud shadows, light scattered through mist and leaves, and local diffuse lighting. The generated river follows the terrain and includes planar reflections, currents, wakes around rocks and rain impacts.
- The main view grows its local light buffer with the scene and culls lights in screen and depth cells. The first four lights retain the dedicated shadow and volumetric slots. Mirror views still use those four lights.
- Reduced the geometry used for reflections and shadow maps, simplified distant grass bends and changed the draw order of distant terrain to reduce overdraw. The forest example includes a six-route playback benchmark with per-frame GPU timings.

### Notes
- Distant hills are visual scenery. Their tree shadows are approximations. The playable forest does not add general rigid-body collision to every plant.
- The procedural example and its capture tools are in the source distribution. The editor and runtime include the forest renderer and its materials.

## [0.1.4] - 2026-12-26

### Added and improved
- Added Scratch-like block scripts: drag, snap and nest blocks per object in the Visual tab. They are saved in the scene and run in editor Play, the Player and exported games. Blocks can also be added by clicking, searched, copied between objects, zoomed and tidied up. The previous node graph stays available next to them. See `docs/BLOCKS.md`.
- Post-process volumes now control every effect: tone curve, auto exposure, white balance, saturation, contrast, hue, lift/gamma/gain, color filter, bloom spread, lens flare, depth of field, camera motion blur, chromatic aberration, lens distortion, film grain, sharpening and ambient occlusion. New fields are neutral, so existing scenes keep their look, except that saturation, contrast and AO values already saved in a volume now take effect. Eight presets and a one-click volume for the whole scene are included.
- Editor Play now runs the same runtime as the Player: the same main camera, clip planes, walk sway, view decorations, articulation, fixed physics clock and cursor capture. Play covers the whole editor window; F11 or Preferences brings the panels back. The Camera inspector sets how the mouse looks around, **Play here** starts at the editor view, the Play shortcut also stops, and the Game tab shows the main camera before Play.
- Added a C# scene API: entity access, creation and destruction, raycasts and trigger callbacks, with changes undone when a script throws. Adding a scripted entity during Play no longer restarts the other scripts of that type. The managed bridge ABI is now 2: rebuild your C# scripts after updating.
- Added alpha blending: per-entity Opacity for cubes and models, and glTF `alphaMode: BLEND`. Blended surfaces are depth sorted, cast no shadows and are absent from reflections. `MASK` is still ignored.
- Embedded skeletal GLB models can be placed in a scene, imported textures are kept within a memory budget, and the Player gained smooth walking, cursor capture and camera decorations.

### Changed behaviour
- Editor Play needs a camera marked **Main Camera**, as the Player always did. Without one it shows a free view and logs a warning.
- For cameras with mouse look, the first Esc frees the cursor and the second one stops Play.

## [0.1.3] - 2026-12-25

### Added and improved
- Added a standalone Cairn CLI, named per-project desktop and dedicated-server build profiles (Windows/Linux, Dev/Release), dependency-based exports and a Windows installer option for user-level CLI PATH.
- Added real .NET 8 C# behaviour compilation and execution with trusted project opt-in, transactional hot reload and desktop export. New projects select C#; legacy projects without a language field retain Rust. Switching the source preference does not rewrite existing scripts.
- Added a separate headless gameplay server and local client integration, with authoritative entity IDs and replicated/interpolated movement. The server and dedicated exporter explicitly reject enabled C# components until managed server gameplay is supported.
- Expanded personal Editor Preferences, shared Project Settings, scene/document undo and Play lifecycle, script editing, model import/cache diagnostics and MCP Agent Presence with local authenticated camera following.
- Added Render Debugger views for real surface/depth/indirect-light/shadow signals, improved clustered LOD and shadow reuse, opt-in post-process volumes for exposure/bloom/vignette, directional lens flare with opaque-depth occlusion, native contrast sharpening and Fast Approximate AA.
- Added opt-in desktop spatial dynamic resolution driven by GPU timing, and experimental local diffuse transport improvements. Existing settings and legacy content retain their defaults.

### Verification and limitations
- The final Windows development verification batch passed 1,087 normal tests (0 failed, 46 ignored). Separate targeted tests exercised real managed compilation, Play/hot reload, packaged Windows desktop execution, two loopback gameplay clients, hidden editor/Hub screenshots and selected GPU effects. These are development and focused fixture checks, not a production FPS guarantee.
- C# authoring requires a compatible .NET 8 SDK; a deployed managed desktop game requires the .NET 8 runtime and the packaged engine bridge. Native Linux end-to-end execution and a Linux installer have not yet been verified.
- Gameplay networking is loopback-only in the verified implementation; no public multiplayer or dedicated C# gameplay claim. Experimental rendering research and optional effects are not a complete production renderer.

## [0.1.2] - 2026-12-23

### Added and improved
- Integrated renderer features: contact and cascaded shadows, water and reflections, volumetric effects, scene materials, LOD and GPU profiling; several advanced modules are experimental.
- Expanded editor UI, asset browser, import/export, scene document handling, visual scripting, animation and debugger workspaces.
- Added voxel world streaming, procedural terrain and hydrology, character and rigid-body simulation, animation, audio and network replication modules.
- Updated Cairn Hub and its Windows application icon; Windows installer packages the engine tools and runtime.

### Notes
- Early development release; not every experimental subsystem is exposed in the editor or fully production-ready.

## [0.1.1]

- Import static GLB models with node transforms, per-primitive PBR materials and embedded PNG or JPEG maps.
- Add a Project browser with rendered GLB thumbnails, model insertion and reload.
- Add Hierarchy drag and drop with undo, Inspector component sections and clearer viewport tools.
- Bundle the Stone Arch project and a per-user Windows editor installer.

## [0.1.0] - Unreleased

### Added
- Initial Cargo workspace (`edition = "2024"`) under `MPL-2.0`.
- Engine split into eleven domain crates (`cairn-base`, `cairn-components`, `cairn-scene`, `cairn-dynamics`, `cairn-sound`, `cairn-gameplay`, `cairn-procedural`, `cairn-collab`, `cairn-script-core`, `cairn-tools`, `cairn-ui`) emitting native `.so`/`.dll` artifacts — `cairn-base` and `cairn-components` are rlib-only and their `cairn_base`/`cairn_components` DLLs are emitted by the thin `cairn-base-dll`/`cairn-components-dll` shim crates; delta time (`Time`), 3D fly-camera (`FlyCamera` with Z in `[0, 1]`), scene graph (`Scene`, `Entity`), and `project.cairn` manifest live in `cairn-base`, `cairn-scene`, and `cairn-tools`. Linkage model documented in `.cargo/config.toml`.
- `cairn-render`: `GpuContext`, `Depth32Float` buffer, `CameraUniform`, instanced 3D `SceneRenderer`, and `OffscreenTarget`.
- `cairn-app`: standalone runtime with `--project <path>` support.
- `cairn-editor`: `rimgui` panel-based editor with Scene Hierarchy, 3D Viewport, Inspector, and Console.
- `cairn-hub`: project manager with recent projects list, project scaffolding, and `Open in Editor`.
- `docs/`: static dark minimalist GitHub Pages landing page.
