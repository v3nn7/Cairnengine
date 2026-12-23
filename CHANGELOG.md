# Changelog

All notable changes to **Cairn Engine** will be documented in this file.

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
