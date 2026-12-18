# Changelog

All notable changes to **Cairn Engine** will be documented in this file.

## [0.1.0] - Unreleased

### Added
- Initial Cargo workspace (`edition = "2024"`) under `MPL-2.0`.
- `cairn-core`: delta time (`Time`), 3D fly-camera (`FlyCamera` with Z in `[0, 1]`), scene graph (`Scene`, `Entity`), and `project.cairn` manifest.
- `cairn-render`: `GpuContext`, `Depth32Float` buffer, `CameraUniform`, instanced 3D `SceneRenderer`, and `OffscreenTarget`.
- `cairn-app`: standalone runtime with `--project <path>` support.
- `cairn-editor`: `egui` panel-based editor with Scene Hierarchy, 3D Viewport, Inspector, and Console.
- `cairn-hub`: project manager with recent projects list, project scaffolding, and `Open in Editor`.
- `docs/`: static dark minimalist GitHub Pages landing page.
