# Changelog

All notable changes to **Cairn Engine** will be documented in this file.

## [0.1.3] - Unreleased

### Added and improved
- Added a standalone Cairn CLI, named per-project desktop and dedicated-server build profiles (Windows/Linux, Dev/Release), dependency-based exports and a Windows installer option for user-level CLI PATH.
- Added real .NET 8 C# behaviour compilation and execution with trusted project opt-in, transactional hot reload and desktop export. New projects select C#; legacy projects without a language field retain Rust. Switching the source preference does not rewrite existing scripts.
- Added a separate headless gameplay server and local client integration, with authoritative entity IDs and replicated/interpolated movement. The server and dedicated exporter explicitly reject enabled C# components until managed server gameplay is supported.
- Expanded personal Editor Preferences, shared Project Settings, scene/document undo and Play lifecycle, script editing, model import/cache diagnostics and MCP Agent Presence with local authenticated camera following.
- Added Render Debugger views for real surface/depth/indirect-light/shadow signals, improved clustered LOD and shadow reuse, opt-in post-process volumes for exposure/bloom/vignette, directional lens flare with opaque-depth occlusion, native contrast sharpening and Fast Approximate AA.
- Added a C# scene API: entity access, creation and destruction, raycasts and trigger callbacks, with changes undone when a script throws. Adding a scripted entity during Play no longer restarts the other scripts of that type. The managed bridge must be rebuilt (ABI 2); existing behaviour DLLs keep working.
- Added alpha blending: per-entity Opacity for cubes and models, and glTF `alphaMode: BLEND`. Blended surfaces are depth sorted, cast no shadows and are absent from reflections. `MASK` is still ignored.
- Added opt-in desktop spatial dynamic resolution driven by GPU timing, and experimental local diffuse transport improvements. Existing settings and legacy content retain their defaults.

### Verification and limitations
- The final Windows development verification batch passed 1,087 normal tests (0 failed, 46 ignored). Separate targeted tests exercised real managed compilation, Play/hot reload, packaged Windows desktop execution, two loopback gameplay clients, hidden editor/Hub screenshots and selected GPU effects. These are development and focused fixture checks, not a production FPS guarantee.
- C# authoring requires a compatible .NET 8 SDK; a deployed managed desktop game requires the .NET 8 runtime and the packaged engine bridge. Native Linux end-to-end execution and a Linux installer have not yet been verified.
- Gameplay networking is loopback-only in the verified implementation; no public multiplayer or dedicated C# gameplay claim. Experimental rendering research and optional effects are not a complete production renderer.
- This is a draft entry. A new matching Release distribution must be built and verified before publication; the prior v0.1.2 installer does not contain these changes.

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
