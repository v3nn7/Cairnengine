# Changelog

All notable changes to **Cairn Engine** will be documented in this file.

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
