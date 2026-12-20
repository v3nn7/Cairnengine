# Cairn Engine

A modular 2D/3D game engine ecosystem (focused on realistic 3D) written in **Rust (edition 2024)**, licensed under **MPL-2.0**.

## Workspace Architecture

```text
├── Cargo.toml
├── crates/
│   ├── cairn-base/          # Allocators, job system, logging, time, UUID, math helpers
│   ├── cairn-base-dll/      # Thin shim emitting cairn_base.dll (base is rlib-only)
│   ├── cairn-components/    # Plain-data entity components (health, triggers, gameplay packs)
│   ├── cairn-components-dll/# Thin shim emitting cairn_components.dll (components is rlib-only)
│   ├── cairn-scene/         # Scene graph, ECS, prefabs, timelines, FlyCamera, play sessions
│   ├── cairn-dynamics/      # Physics, raycasts, navigation, cloth, ragdolls, vehicles
│   ├── cairn-sound/         # Spatial audio world, WAV decoding, audio mixer
│   ├── cairn-gameplay/      # Abilities, quests, inventory, crafting, dialogue, weather
│   ├── cairn-procedural/    # Landscapes, procedural cities/dungeons, voxel chunks
│   ├── cairn-collab/        # Collaboration sessions, protocol, network sync
│   ├── cairn-script-core/   # C-ABI scripting contracts, script host, visual scripting
│   ├── cairn-tools/         # Projects, pak archives, crypto containers, profilers
│   ├── cairn-ui/            # UI models/screens, photo mode, accessibility
│   ├── cairn-sdk/           # Zero-dependency SDK for Rust `cdylib` game scripts (rlib)
│   ├── cairn-render/        # GpuContext (wgpu), DepthTexture, SceneRenderer, offscreen
│   ├── cairn-crypto/        # Standalone crypto DLL
│   ├── cairn-physics/       # Standalone physics DLL
│   ├── cairn-audio/         # Standalone audio DLL
│   ├── cairn-scripting/     # Standalone scripting DLL
│   ├── cairn-app/           # Standalone runtime launching a scene (--project <path>)
│   ├── cairn-editor/        # Cairn Editor: egui panel UI (Scene Hierarchy, 3D Viewport, Inspector, Console)
│   ├── cairn-hub/           # Cairn Hub: project launcher (recent projects, project creation, Open in Editor)
│   └── cairn-mcp/           # Headless MCP server (stdio JSON-RPC 2.0) for AI coding agents
└── docs/                    # Static GitHub Pages landing page (index.html, style.css)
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

Engine crates (`cairn-base` … `cairn-ui`, plus `cairn-render`) use `crate-type = ["rlib", "dylib"]`: Rust consumers link each crate's `rlib` (upstream dependencies statically embedded, which keeps `cargo build`/`cargo test` conflict-free), while native dynamic libraries (`.so` on Linux, `.dll` on Windows, `.dylib` on macOS) are still emitted for distribution. `cairn-base` and `cairn-components` are the exceptions — rlib-only, with their DLL artifacts emitted by thin shim crates (`crates/cairn-base-dll`, `crates/cairn-components-dll`) — because rustc rejects units that dynamically link 2+ sibling engine dylibs sharing statically-embedded crates, which would break `cargo build -p <consumer>` subset builds; `.cargo/config.toml` documents the full linkage model. `$ORIGIN` / `@executable_path` rpath remains configured in `.cargo/config.toml` for Linux/macOS.

## GitHub Pages & Cloudflare R2 Releases

- **GitHub Pages:** `.github/workflows/pages.yml` automatically deploys `docs/` on pushes to `main`. In GitHub repository **Settings → Pages**, set **Source** to **GitHub Actions**.
- **Cloudflare R2:** `.github/workflows/release-r2.yml` builds Linux (`.tar.gz` with `.so`) and Windows (`.zip` with `.dll`) release bundles on `v*` tags or manual dispatch and uploads them to R2. Configure these repository secrets in **Settings → Secrets and variables → Actions**:
  - `R2_ACCOUNT_ID`
  - `R2_ACCESS_KEY_ID`
  - `R2_SECRET_ACCESS_KEY`
  - `R2_BUCKET_NAME`

## Headless MCP Server (`cairn-mcp`)

`cairn-mcp` exposes Cairn Engine's headless `wgpu` renderer, scene graph, camera, simulation stepping, and `naga` WGSL shader validator over **Model Context Protocol (`stdio` / JSON-RPC 2.0)**.

### Available Tools
- `load_scene(path)` — load a `.cairn_scene.json` or `project.cairn` directory
- `create_project(path, name, template?)` — scaffold a new Cairn project (`demo` or `empty`) and load it
- `save_scene(path?)` — save the current scene to disk
- `scene_tree()` — inspect entities, transforms, and camera state as JSON
- `scene_reset()` — reset scene, camera, and simulation counters to the default demo
- `entity_spawn(name, position)` — spawn a new entity in the scene
- `batch_spawn(entities)` — spawn multiple entities with optional scale/color in one call
- `entity_set_transform(id, position, rotation, scale)` — update entity transform
- `entity_set_color(id, color, visible?)` — update entity RGB color and visibility
- `entity_set_material(id, color?, roughness?, metallic?, ao?, normal_map?)` — update PBR material properties
- `entity_delete(id)` — remove an entity from the active scene
- `entity_duplicate(id, offset?)` — clone an entity with an optional position offset
- `entity_rename(id, name)` — rename an entity in the active scene
- `entity_find(name_contains)` — search entities by case-insensitive name substring
- `export_glb(path)` — export visible scene entities to glTF 2.0 binary (`.glb`)
- `export_obj(path)` — export visible scene entities to Wavefront OBJ (`.obj`)
- `set_environment(sun_azimuth_deg?, sun_elevation_deg?, sky_color?, sun_color?)` — configure sun & sky lighting
- `spawn_procedural_cairn(x, z, seed?)` — spawn a 5-stone procedural cairn stack
- `raycast(uv_x, uv_y, aspect?)` — pick the entity under normalized viewport UV coordinates
- `scene_bounds()` — compute world-space AABB (`min`, `max`, `center`, `extent`) of visible entities
- `camera_frame_scene(fov_deg?)` — automatically frame all visible scene entities
- `camera_set(position, target, fov_deg)` — aim the camera and set FOV
- `step_frames(n, dt)` — advance simulation time by `n` frames
- `render_frame(width, height, output_path, shading_mode?)` — render headless `Rgba8UnormSrgb` frame (`shaded`, `wireframe`, `shaded_wire`, `unlit`, `normals`) to PNG
- `check_shaders(path)` — validate a WGSL shader file with line/column diagnostics

### OpenCode CLI Configuration (`opencode.json`)
```json
{
  "$schema": "https://opencode.ai/config.json",
  "mcp": {
    "cairn": {
      "type": "local",
      "command": ["cargo", "run", "--quiet", "-p", "cairn-mcp"],
      "enabled": true
    }
  }
}
```
