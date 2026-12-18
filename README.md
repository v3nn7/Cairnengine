# Cairn Engine

A modular 2D/3D game engine ecosystem (focused on realistic 3D) written in **Rust (edition 2024)**, licensed under **MPL-2.0**.

## Workspace Architecture

```text
├── Cargo.toml
├── crates/
│   ├── cairn-core/       # Time (delta time), FlyCamera 3D (WASD + mouse, Z [0,1]), Scene, project.cairn manifest
│   ├── cairn-render/     # GpuContext (wgpu), DepthTexture (Depth32Float), CameraUniform, SceneRenderer (swapchain & offscreen)
│   ├── cairn-app/        # Standalone runtime launching a scene (--project <path>)
│   ├── cairn-editor/     # Cairn Editor: egui panel UI (Scene Hierarchy, 3D Viewport, Inspector, Console)
│   └── cairn-hub/        # Cairn Hub: project launcher (recent projects, project creation, Open in Editor)
└── docs/                 # Static GitHub Pages landing page (index.html, style.css)
```

### Note on `wgpu` / `egui-wgpu` Versions
The latest `egui-wgpu` release on crates.io (`0.38.1`) depends on `wgpu = "30.0"`, so the workspace pins `wgpu = "30"`, `winit = "0.30"`, `egui = "0.38"`, `egui-wgpu = "0.38"`, and `egui-winit = "0.38"`. This ensures `cairn-render` and `cairn-editor` share the exact same `wgpu::Device` and `wgpu::TextureView` types for the offscreen 3D Viewport.

## Running

### Cairn Hub (Project Manager)
```bash
cargo run -p cairn-hub
```

### Cairn Editor
```bash
# Sandbox mode (default demo scene)
cargo run -p cairn-editor

# Open an existing project
cargo run -p cairn-editor -- --project /path/to/project
```

**3D Viewport Controls:** hold **Right Mouse Button** over the Viewport and use `WASD` + `Q/E` (or `Space`/`Ctrl`), hold `Shift` to boost speed.

### Standalone Runtime (`cairn-app`)
```bash
cargo run -p cairn-app -- --project /path/to/project
```

### Build & Test
```bash
cargo test --workspace
cargo build --workspace
```
