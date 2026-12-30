# Cairn Engine — Master Architecture Roadmap

Status legend: `[x]` implemented & tested · `[~]` partial / foundational · `[ ]` planned

## 1. Architektura i Rdzeń (`cairn-base` + crate'y domenowe po rozbiłce `cairn-core`)
- [x] `MemoryAllocators`: `ArenaAllocator`, `FrameAllocator`, `PoolAllocator<T>` (`alloc.rs`)
- [x] `LockFreeQueue<T>`: bounded wait-free SPSC ring queue (`lock_free.rs`)
- [x] `Uuid`: zero-dep 128-bit UUID v4 (`uuid.rs`)
- [x] `Profiler`: scope timing & EMA telemetry (`profiler.rs`)
- [x] `PakArchive`: `CAIRNPAK` v1 binary archive with FNV-1a checksums (`pak.rs`)
- [x] `ProjectTemplates`: `ProjectManifest`, `ProjectTemplate` (`project.rs`)
- [x] Workflowy GitHub Actions (`ci.yml`, `pages.yml`, `release-r2.yml`)
- [x] `JobSystem` (multi-threaded worker pool scheduler & `parallel_for`, `job.rs`)
- [x] `ArchetypeStore` (archetype-based ECS with swap-remove columns, `ecs.rs`)
- [ ] `CrashHandler`, structured `Log` sink
- [ ] Cross-platform parity: Windows, Linux (`WaylandPointerLock`), Android, WebGPU/Wasm

## 2. Zaawansowany Renderer (`cairn-render`, `wgpu 30`)
- [x] Multi-backend `wgpu` (Vulkan, D3D12, WebGPU)
- [x] Windowed & headless (`new_headless`, `render_to_png`, `readback_texture_rgba`)
- [x] Cook-Torrance GGX PBR (`InstanceRaw` roughness/metallic/ao/normal_map)
- [x] Directional sun shadow map (2048×2048 `Depth32Float`, 3×3 PCF)
- [x] Dynamic tiled Point/Spot lighting (GPU buffer grows on demand, first 4 eligible for atlas shadows and volumetrics)
- [x] [Alder Vale](../examples/alder-vale/README.md) procedural woodland with instancing, three tree LODs, understory, wind, rain, terrain and river reflections
- [x] Shading modes (`Shaded`, `Wireframe`, `Shaded+Wire`, `Unlit`, `Normals`)
- [x] Atmospheric fullscreen sky (`sky.wgsl`) & ACES tone mapping
- [x] `RenderGraph` (`render_graph.rs`) & `TransientImagePool` (`transient_pool.rs`)
- [x] `ImageDiff` (`image_diff.rs`)
- [ ] `RenderThread`
- [ ] `GpuCulling`, `Meshlets`, `VirtualShadowMap`, `SdfGi`, `RestirLighting`
- [ ] `LightGrid`, `LightProbes`, `ReflectionProbes`, `EnvironmentMap` / `EnvironmentCache`
- [ ] `GpuParticles`, `HudRenderer`, `Sprites`
- [ ] `TextureCompression`, `TextureCooker`, `MeshCooker`, `MeshLod`, `MeshOptimize`

## 3. Assety i Scena
- [x] Parent/child scene hierarchy (`world_matrix`, cycle-safe reparent, recursive delete)
- [x] Ray-picking (`pick_entity`)
- [x] Exporters: glTF 2.0 binary (`.glb`), Wavefront `.obj`
- [x] Procedural Cairn generator
- [x] [Static GLB import](../examples/stone-arch/README.md) with node transforms, triangles, UV0 and PBR factors in the editor and runtime
- [x] Embedded GLB textures (PNG/JPEG on UV0, base color, metallic-roughness and tangent-space normals)
- [ ] FBX, EXR, standalone images
- [x] `Prefab` (subtree capture/instantiate with ID remapping, `prefab.rs`)
- [x] `ScenePatch` (serializable incremental mutation ops, `prefab.rs`)
- [x] `Timeline` (`Vec3Track`, `InterpolationMode`, keyframe playback, `timeline.rs`)
- [x] `Landscape` (heightfield sculpting, bilinear height & normal queries, `landscape.rs`)
- [ ] `MaterialGraph`, `WorldStreaming`, `MultiScene`, `Particles`

## 4. Runtime, Fizyka, AI, Audio i Skryptowanie
- [~] Component data models: `RigidbodyComponent`, `BoxColliderComponent`, `LightComponent`, `CameraComponent`, `ScriptComponent`, `AudioSourceComponent`
- [x] `PhysicsWorld` (3D gravity, drag, `RigidbodyComponent` + `BoxColliderComponent` ground collisions, `physics.rs`)
- [ ] `ActiveRagdoll`, `VehicleDynamics`
- [x] `AnimatorStateMachine` (parameter-driven state transitions, `animation.rs`)
- [x] `ProceduralIk` (analytical two-bone IK solver, `ik.rs`)
- [ ] `AnimationSystem`, `TimelineSystem`
- [x] `Navigation` (grid A* pathfinding, `navigation.rs`)
- [x] `RvoCrowd` (crowd avoidance steering, `navigation.rs`)
- [ ] `AudioWorld`, `SpatialAcoustics`
- [x] Native Rust `cdylib` hot-reload scripting C ABI (`ScriptVTable`, `ScriptModuleDescriptor`, `scripting.rs`)
- [ ] Dynamic library loader / file watcher for hot-reload execution
- [ ] `VisualScript` + graph editor
- [x] `InputActions`, `Localization`, `SaveData` (`runtime.rs`)
- [~] Godot-style `Control` layout: anchors/offsets, 16 preset'ów + inverse detection, grow directions, size flags, min/max chain, `fit_child_in_rect`, VBox/HBox/Margin/Panel passes, `resolve_ui_tree` (`control_layout.rs`, 32 tests) — rendering rimgui + integracja edytora pending
- [ ] `GameUi`, `GameMenu`, `UiDocument`, `UiScreens`, `ClientPrediction`

## 5. Edytor, Hub, MCP i Współpraca
- [x] `SceneHierarchyPanel` (tree, PPM context menu, drag & drop reparent, inline rename, visibility eye)
- [x] `InspectorPanel` (Entity ID/Static, Tag/Layer, Transform, Mesh Renderer, PBR Material Properties, per-component remove `×`, `+ Add Component`)
- [x] `ContentBrowserPanel` (Asset Browser with search + live project dir scan)
- [x] `ConsolePanel` (live log stream + `MCP: Ready` status badge)
- [x] `ProfilerPanel` (FPS / frame time / entity & viewport readout)
- [x] `TransformGizmo` (Move, Rotate, Scale + grid snap) & `ColliderGizmo` (world-space wireframe)
- [x] `McpServer` (`cairn-mcp`, stdio JSON-RPC 2.0, 40 tools incl. `entity_set_material`)
- [x] Hub & Launcher (`cairn-hub`, project list, starter templates, `UpdateManifest`)
- [x] `StandalonePlayer` (`cairn-app`)
- [ ] `MaterialEditor`, `GraphEditorPanel`, `CodeEditorPanel`, `LandscapeEditorPanel`, `TilemapPalettePanel`, `TimelinePanel`, `UiEditorPanel`, `QuickOpen`, `Thumbnails`
- [ ] `EditorInstaller`, `EditorRegistry`, `Signature`, `ZipExtractor`, `HubUpdate`
- [ ] `CollabServer`, `CollabClient`, `SceneSync`, `AssetTransfer`, `HostIdentity`, `CollabUi`
- [ ] `GameExporter`, `DiscordPresence`, `Gamepad`
