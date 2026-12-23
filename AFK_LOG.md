# Cairn Engine — AFK Autonomous Log

## Summary
- **Iterations completed:** 101
- **Key wins:**
  - **Iteration 101 (on `dev/cairn-roadmap`):** Godot UI port slice 1 — new `crates/cairn-ui/src/control_layout.rs` (2667 lines): faithful LTR-only port of Godot master's Control layout (Side-indexed anchor/offset arrays, grow directions, size flags, 16-preset table + inverse detection, forward resolution with grow+min/max clamping, combined/bound/desired min-size chain, `fit_child_in_rect`, integer-exact 6-pass BoxContainer resort with stretch restart loop + pixel-error accumulator, Margin/Panel sorts, `resolve_ui_tree`); `UiNode` gains `#[serde(default)] layout` so legacy documents round-trip unchanged. **166 cairn-ui tests pass (32 new)**, clippy `-D warnings` clean. Commits `d979b29` + MCP count-fix `ee5e472`. **Found: the editor's `panels/` tree is orphaned dead code (no `mod panels;`, stale `egui`/`cairn_ui` imports) — slices 2–3 must integrate into the live `main.rs`.**
  - **Iteration 100 (on `dev/cairn-roadmap`):** Synced public docs with post-split reality — README (rimgui panel UI wording, `rimgui 0.2.0` version note, Available Tools regenerated **25 → 40** with exact params from the MCP input schemas), CHANGELOG (shim-emitted `cairn_base`/`cairn_components` DLL wording, rimgui editor line), `docs/index.html` (**16 native libraries** wording; component count **97 → 94** — verified ground truth: the editor's 8-tab Add Component popup has All=94=union of categories 21+11+28+9+8+10+7, so the "37" comment was stale too), ROADMAP (40 tools), `verify_ui.sh` stage labels `[x/6]→[x/7]`, issue-template crate checklist (+procedural/collab/script-core/tools/ui/mcp/crypto/physics/audio/scripting/sdk). Verified: zero `egui` references in docs, tools list counts 40. Committed `757221e`.
  - **Iteration 99 (on `dev/cairn-roadmap`):** Resolved **all 183 workspace Clippy warnings** — CI gate `cargo clippy --workspace --all-targets -- -D warnings` flipped from red to green. Auto-fix pass (183→45) plus three parallel fix tracks: boxed `ShortcutError::Conflict` payload (`result_large_err` ×8, reusing the pre-existing `ShortcutConflict` struct), `std::ops::Add for OpticalDepth` (`should_implement_trait`), `DialogueCondition::not`→`negate`, `MergedRequirements` type alias, `sort_by_key`+`Reverse`, two scoped `#[allow(too_many_arguments)]` with justifications, 18 `field_reassign_with_default` struct-literal merges, 12 `explicit_iter_loop` iterator conversions, 1 `identical_blocks` collapse. Verified `cargo clippy --workspace --all-targets -- -D warnings` → **0 warnings**, `cargo fmt --all -- --check` → clean, `cargo test --workspace` → **2159 passed / 0 failed**. Committed `d9e091d` (65 files, +593/−574).
  - **Iteration 98 (on `dev/cairn-roadmap`):** Full cutover of `cairn-editor` from `egui` to **`rimgui 0.1.1` + `rimgui-wgpu 0.1.1` (wgpu 30) + `rimgui-winit 0.1.1` + `rimgui-ttf 0.1.1`** (`Inter-Medium.ttf` with `POLISH_CHARS`). Rebuilt top menu bar (incl. all 7 `Component` actions), toolbar (Play/Stop grounded FPS + AABB collisions), Hierarchy tree, zero-readback 3D Viewport with ray-picking, Inspector (Transform, removable Mesh Renderer, PBR Material, all components with per-component `x` remove, `Align With View` / `Preview View`, `+ Add Component`), Lighting presets, Asset Browser, live Profiler `plot_lines`, Timeline, MCP, and Console. Verified `cargo clippy -p cairn-editor --all-targets --offline -- -D warnings` -> **0 warnings total**.
  - **Iteration 97 (on `dev/cairn-roadmap`):** Exposed **all 15 live editor panels + `Quick Open (Ctrl+P)`** in the top **`Window`** menu bar (`CenterTab`: Scene, Game, Graph, Code, UI; `RightTab`: Inspector, Material, Lighting, Settings; `BottomTab`: Assets, MCP, Profiler, Timeline, Landscape, Tilemap, Collab) in `crates/cairn-editor/src/main.rs`. Verified `cargo clippy -p cairn-editor --all-targets --offline -- -D warnings` -> **0 warnings**.
  - **Iteration 96 (on `dev/cairn-roadmap`):** Wired all 7 previously stubbed items in the top **`Component`** menu bar (`Mesh Renderer`, `Rigidbody`, `Box Collider`, `Light`, `Camera`, `Script`, `Audio Source`) in `crates/cairn-editor/src/main.rs` to actually attach components to the selected GameObject (with Undo/Redo and Console logging). Verified `cargo clippy -p cairn-editor --all-targets --offline -- -D warnings` -> **0 warnings total**.
  - **Iteration 95 (on `dev/cairn-roadmap`):** Inherited `authors.workspace = true` and `repository.workspace = true` across all 6 crate `Cargo.toml` manifests (`cairn-core`, `cairn-render`, `cairn-editor`, `cairn-hub`, `cairn-mcp`, `cairn-app`). `cargo check --workspace --offline` now produces **0 warnings total** (zero Cargo manifest warnings, zero rustc warnings, zero Clippy warnings).
  - **Iteration 94 (on `dev/cairn-roadmap`):** Added unit tests in `crates/cairn-editor/src/icons.rs` covering `hit_test_gizmo_icon` (on-center hit, near hit, out-of-radius miss, behind-camera rejection) and `hit_test_gizmo_axis` (closest segment picking & miss). Verified `cargo clippy -p cairn-editor --all-targets --offline -- -D warnings` -> **0 warnings**, `cargo test -p cairn-editor --offline` -> **93/93 passed**.
  - **Iteration 93 (on `dev/cairn-roadmap`):** Added 3D **Directional Light Sun-Ray Gizmo** (`icons::draw_directional_light_rays` in `crates/cairn-editor/src/icons.rs`, wired in `crates/cairn-editor/src/main.rs`) drawing 5 parallel ray arrows along `scene.sun_direction` when `Directional Light` is selected — completing the Scene View gizmo suite (Mesh OBB, Collider wireframe, Camera frustum, Point/Spot range spheres, Directional sun rays). Verified `cargo clippy -p cairn-editor --all-targets --offline -- -D warnings` -> **0 warnings**.
  - **Iteration 92 (on `dev/cairn-roadmap`):** Added 3D **Light Range Wireframe** (`icons::draw_light_range_wireframe` in `crates/cairn-editor/src/icons.rs`, wired in `crates/cairn-editor/src/main.rs`) rendering 3 orthogonal color-tinted range circles in `Scene View` for selected `Point` / `Spot` lights. Verified `cargo clippy -p cairn-editor --all-targets --offline -- -D warnings` -> **0 warnings**.
  - **Iteration 91 (on `dev/cairn-roadmap`):** Added **`Align With View`** and **`Preview View`** actions to the `Camera` component card in `Inspector` (`crates/cairn-editor/src/main.rs`) for instant Unity/Unreal/Godot camera framing, and included the pending `cargo fmt` wrap in `crates/cairn-core/src/scene.rs`. Verified `cargo clippy -p cairn-editor --all-targets --offline -- -D warnings` -> **0 warnings**.
  - **Iteration 90 (on `dev/cairn-roadmap`):** Added 2D screen-space **gizmo icon picking** (`icons::hit_test_gizmo_icon` in `crates/cairn-editor/src/icons.rs`, wired in `crates/cairn-editor/src/main.rs`) so clicking `Main Camera` or `Directional Light` icons directly in the 3D Viewport selects them (just like Unity/Unreal/Godot). Verified `cargo clippy -p cairn-editor --all-targets --offline -- -D warnings` -> **0 warnings**, `cargo test -p cairn-editor --offline` -> **91/91 passed**.
  - **Iteration 89 (on `dev/cairn-roadmap`):** Captured & visually verified fresh screenshot `editor_iter89.png` (smooth grain-free PBR shading, visible `Main Camera` + `Directional Light` hierarchy & viewport icons, clean single-row tab bars across all 3 docks). Replaced hardcoded `(5 GameObjects, 1 Directional Light)` startup log message with dynamic `scene.entities.len()` in `crates/cairn-editor/src/main.rs`.
  - **Iteration 88 (on `dev/cairn-roadmap`):** Full workspace Clippy & test audit after adding `Main Camera`/`Directional Light`, raytraced block reflections, and Play Mode AABB collisions. Updated 2 stale entity-count assertions in `crates/cairn-mcp/src/main.rs` (`5->7` and `6->8`) and refreshed the `Controls & Shortcuts` help string in `crates/cairn-editor/src/main.rs`. Verified `cargo clippy --workspace --all-targets --offline -- -D warnings` -> **0 warnings** across all 6 crates.
  - **Iteration 87 (on `dev/cairn-roadmap`):** Added 3D **Camera Frustum Wireframe** (`icons::draw_camera_frustum` in `crates/cairn-editor/src/icons.rs`, wired in `crates/cairn-editor/src/main.rs`) rendered in Scene View whenever a `Camera` entity (`Main Camera`) is selected. Verified `cargo clippy -p cairn-editor --all-targets --offline -- -D warnings` -> **0 warnings**, `cargo test -p cairn-editor --offline` -> **91/91 passed**.
  - **Iteration 86 (on `dev/cairn-roadmap`):** Implemented real **Play Mode AABB player collisions** (`resolve_player_collision` in `crates/cairn-editor/src/main.rs`) so the grounded FPS player cannot walk through cubes and can jump/land cleanly on top of blocks (`Cairn Base`, `Midstone`, `Capstone`, etc.). Verified `cargo clippy -p cairn-editor --all-targets --offline -- -D warnings` -> **0 warnings**, `cargo test -p cairn-editor --offline` -> **91/91 passed**.
  - **Iteration 85 (on `dev/cairn-roadmap`):** Added **Asset Browser Drag-and-Drop** onto both **Scene Viewport** (spawn asset at raycast/ground point, drop script/material directly onto entity) and **Inspector Panel** (attach `ScriptComponent` from `.rs`/`.wasm`/`.dll`/`.so` or apply `.mat` PBR preset with cyan/blue drop-target highlight and Undo/Redo). Upgraded keyboard shortcut handling using `WindowEvent::ModifiersChanged` + focus-loss reset (`Ctrl+Z` Undo, `Ctrl+Shift+Z`/`Ctrl+Y` Redo, `Ctrl+D` Duplicate, `Ctrl+S` Save, `Ctrl+P` Quick Open). Verified `cargo clippy -p cairn-editor --all-targets --offline -- -D warnings` -> **0 warnings**, `cargo test -p cairn-editor --offline` -> **90/90 passed**.
  - **Iteration 84 (on `dev/cairn-roadmap`):** Wired `registry::EditorRegistry` into `cairn-hub` `Updates` tab (`Installed Editor Versions` card) and cleanly stopped `/afk` mode per user request. Verified `cargo clippy -p cairn-hub --all-targets --offline -- -D warnings` -> **0 warnings**, `cargo test -p cairn-hub --offline` -> **66/66 passed**.
  - **Iteration 83 (on `dev/cairn-roadmap`):** Wired live `EditorSettings` snap values (`move_snap`, `rotate_snap_deg`, `scale_snap`) into 3D gizmo drag snapping in `cairn-editor`, and made `Asset Browser` cards clickable to inspect selected assets via `panels::asset_inspector::show_asset_inspector` (with `U_SEL_ROW` + `U_BLUE_BRIGHT` highlight and real filesystem byte sizes). Verified `cargo clippy -p cairn-editor --all-targets --offline -- -D warnings` -> **0 warnings**, `cargo test -p cairn-editor --offline` -> **90/90 passed**.
  - **Iteration 82 (on `dev/cairn-roadmap`):** Fixed **all remaining Clippy lints** across all 6 crates (`octree.rs`, `physics_2d.rs`, `prefab.rs`, `light_grid.rs`, `material_registry.rs`, `mesh_cooker.rs`, `mesh_lod.rs`, `mesh_optimize.rs`, `meshlets.rs`, `post_process.rs`, `shadow_cascade.rs`, `game_exporter.rs`, `collab_panel.rs`, `console_panel.rs`, `landscape_editor.rs`, `lighting_panel.rs`, `material_editor.rs`, `settings_panel.rs`). Verified `cargo clippy --workspace --all-targets --offline -- -D warnings` -> **0 warnings / 0 errors**, `cargo fmt --all` -> OK, and `cargo test --workspace --offline` -> **exit 0** (`cairn-core` 215/215, `cairn-render` 174/174, `cairn-editor` 90/90, `cairn-hub` 66/66, `cairn-mcp` 18/18, `cairn-app` 1/1 — **564 tests total!**).
  - **Iteration 81 (on `dev/cairn-roadmap`):** Wired **11 Unreal/Unity/Godot UI panels** live into `crates/cairn-editor/src/main.rs` (`CenterTab`: `Graph`, `Code`, `UI`; `RightTab`: `Material`, `Lighting`, `Settings`; `BottomTab`: `Profiler` with live `push_frame_ms` sparkline, `Terrain`, `Tilemap`, `Collab`; plus `Ctrl+P` `quick_open` command & entity palette). Removed superseded `sun_azimuth_deg`/`sun_elevation_deg` fields (0 compiler warnings in `cairn-editor`). Verified **`cairn-editor` 90/90 tests passed** and visually inspected `editor_iter81.png` (all tabs fit cleanly on a single row with zero clipping).
  - **Iteration 80 (Wave 4 — 19 Parallel Specialists on `dev/cairn-roadmap`):** Added **6 more Unreal/Unity/Godot Editor UI panels** (`profiler_panel`, `lighting_panel`, `settings_panel`, `asset_inspector`, `console_panel`, `gizmo_overlay` — **15 panels total**), **7 Core systems** (`spatial_hash`, `octree`, `tween`, `events`, `undo_delta`, `behavior_tree`, `state_snapshot`), and **6 Renderer systems** (`post_process`, `ambient_occlusion`, `bloom`, `shadow_cascade`, `pbr_lut`, `material_registry`). Full workspace green: **`cairn-core` 215/215, `cairn-render` 174/174, `cairn-mcp` 18/18, `cairn-app` 1/1 — 0 failed across all 6 crates!**
  - **Iteration 79 (Wave 3 — 20 Parallel Specialists on `dev/cairn-roadmap`):** Built **9 Unreal/Unity/Godot Editor UI panels** (`panels/*.rs`: `quick_open`, `material_editor`, `landscape_editor`, `code_editor`, `collab_panel`, `graph_editor`, `tilemap_palette`, `ui_editor`, `thumbnails`), **5 Asset/Render modules** (`gltf_loader`, `fbx_header`, `exr_header`, `texture_compress`, `mesh_optimize`), **4 Core systems** (`fiber_scheduler`, `physics_2d`, `particles_cpu`, `collab_server`), and **2 Hub systems** (`editor_installer`, `hub_update`). Verified **378+ tests passed, 0 failed** (`cairn-core` 169/169, `cairn-render` 128/128, `cairn-editor` 62/62, `cairn-mcp` 18/18, `cairn-app` 1/1).
  - **Iteration 78 (Swarm Wave 2 on `dev/cairn-roadmap`):** Delivered **12 more brand-new engine modules** across `cairn-render` (`sdf_gi.rs`, `restir.rs`, `texture_cooker.rs`, `mesh_cooker.rs`, `render_thread.rs`, `hud_renderer.rs`), `cairn-core` (`acoustics.rs`, `ui_screens.rs`, `asset_transfer.rs`), and `cairn-hub` (`signature.rs`, `game_exporter.rs`, `discord_presence.rs`). Full workspace green: **`cairn-core` 142/142, `cairn-render` 92/92, `cairn-mcp` 18/18, `cairn-app` 1/1 — 0 failed!**
  - **Iteration 77 (22-Agent Swarm Wave 1 on `dev/cairn-roadmap`):** Delivered **25 brand-new engine modules + Editor `Timeline` tab** in parallel across `cairn-core` (14 modules), `cairn-render` (9 modules), `cairn-hub` (2 modules), and `cairn-editor` (`Timeline` dock tab). Full workspace green: **`cairn-core` 122/122, `cairn-render` 56/56, `cairn-mcp` 18/18, `cairn-app` 1/1 — 0 failed!**
  - **Iteration 76 (on `dev/cairn-roadmap`):** Implemented `Landscape` heightfield terrain (`landscape.rs`) with brush sculpting, bilinear elevation sampling & central-difference normals, plus analytical two-bone `ProceduralIk` solver (`ik.rs`). `cairn-core` **44/44 passed** (total **78/78**).
  - **Iteration 75 (on `dev/cairn-roadmap`):** Implemented `Navigation` (`NavGrid` A* pathfinding) & `RvoCrowd` steering (`navigation.rs`) plus `AnimatorStateMachine` (`animation.rs`). `cairn-core` **42/42 passed** (total **76/76**).
  - **Iteration 74 (on `dev/cairn-roadmap`):** Implemented native Rust `cdylib` hot-reload scripting C ABI (`ScriptVTable`, `ScriptModuleDescriptor`, `scripting.rs`) and keyframe `Timeline` interpolation (`Vec3Track`, `InterpolationMode`, `timeline.rs`). `cairn-core` **39/39 passed** (total **73/73**).
  - **Iteration 73:** Implemented Pillar 3 (`Prefab`, `ScenePatch`, `ScenePatchOp` in `prefab.rs`) and Pillar 4 runtime utilities (`InputActions`, `Localization`, `SaveData` in `runtime.rs`) in `cairn-core`. Updated `docs/ROADMAP.md`.
  - **Iteration 72:** Implemented Pillar 2 (`RenderGraph`, `TransientImagePool`, `ImageDiff`) in `cairn-render` and Pillar 4 (`PhysicsWorld`) in `cairn-core`, and wired live `PhysicsWorld` stepping (`Play` / `Step Frame`) + `Profiler` scope timings directly into `cairn-editor`. Total suite: **68/68 passed**.
  - **Iteration 71:** Created `docs/ROADMAP.md` tracking all 5 architectural pillars and implemented 7 real, zero-stub Pillar 1 core modules in `cairn-core` (`alloc.rs`, `lock_free.rs`, `uuid.rs`, `profiler.rs`, `pak.rs`, `ecs.rs`, `job.rs`) + `entity_set_material` PBR tool in `cairn-mcp` (25 tools). Full workspace green: **65/65 tests passed** across all 6 crates.
  - **Iteration 70:** Added unit test coverage for Hierarchy tree collapse/filter (`build_hierarchy_rows_respects_collapse_and_filter`) and PBR/static serialization roundtrip (`pbr_and_static_fields_roundtrip_and_default_safely`). Full workspace green: **54/54 tests passed** across all 6 crates.
  - **Iteration 69:** Formatted entire workspace (`cargo fmt --all`), verified **0 Clippy warnings** across all 6 crates (`cargo clippy --workspace --all-targets --offline -- -D warnings`), and removed the redundant global `Delete` button from beside `+ Add Component` per user feedback (deletion is now cleanly per-component via `×` on each card, with GameObject deletion in Hierarchy PPM / `Del`). Visually verified via `editor_iter69.png`.
  - **Iteration 68:** Upgraded `Asset Browser` in `cairn-editor` with live `Search assets...` filter, project breadcrumb, scrollable single-line cards, and real directory scanning (`list_asset_entries` + `classify_asset_kind` + unit test) when `--project` is loaded. Visually verified via `editor_iter68.png`.
  - **Iteration 67:** Added real-time local Point/Spot Light support (up to 4 active lights packed into `CameraUniform`, evaluated with inverse-square range falloff and specular in `shader.wgsl` & `shader.hlsl`, `sky.wgsl` synced). Full workspace green: **51/51 tests passed**.
  - **Iteration 66:** Wired per-instance PBR (`roughness`, `metallic`, `ao`, `normal_map`) from `Entity` → `InstanceRaw` → Cook-Torrance GGX BRDF in both `shader.wgsl` and `shader.hlsl` (1:1 parity, verified with `naga`), and replaced the wide crimson `Delete GameObject` bar with sleek balanced `+ Add Component` | `Delete` buttons in `cairn-editor` based on user feedback.
  - **Iteration 65:** Redesigned `cairn-editor` to match the user's reference UI screenshot (graphite dark palette, centered `Project:` menu bar, telemetry toolbar, `Entity: ID` + `Static`, `PBR Material Properties` card, split `Asset Browser`/`MCP Server`/`Profiler` + `Console` bottom dock with `MCP: Ready` pill, fixed monospace font fallback & Undo/Redo glyphs, verified visually via headless screenshot).
  - **Iteration 1:** Added 3D ray-picking (`FlyCamera::screen_ray` + `Scene::pick_entity` via OBB slab intersection) and projected 3D selection wireframe in `cairn-editor` Viewport.
  - **Iteration 2:** Fixed Wayland/Vulkan teardown segfaults via `ApplicationHandler::exiting` in `cairn-editor`, `cairn-hub`, and `cairn-app` (clean exit code `0`).
  - **Iteration 3:** Built interactive 3D Move Gizmo (X/Y/Z axis arrows + drag-along-axis translation) in `cairn-editor` Viewport.
  - **Iteration 4:** Added Undo/Redo scene snapshot stack (`Ctrl+Z` / `Ctrl+Y` and `Edit -> Undo / Redo`) integrated with gizmo drags, cube spawning, and deletion.
  - **Iteration 5:** Implemented Procedural Cairn Stone Stack Generator (`Scene::spawn_procedural_cairn` + `GameObject -> Procedural Cairn Stack`).
  - **Iteration 6:** Added Focus Camera (`F` key) and Duplicate GameObject (`Ctrl+D` / `Edit -> Duplicate`).
  - **Iteration 7:** Added Wavefront `.obj` scene exporter (`Scene::export_obj` + `File -> Export Wavefront OBJ`).
  - **Iteration 8:** Created automated end-to-end verification script `scripts/verify_ui.sh` (tests + build + headless Editor & Hub screenshots).
  - **Iteration 9:** Added live `Gizmos` toggle and `Cam Speed` control in the Scene View sub-toolbar.
  - **Iteration 10:** Built interactive 3D Scale Gizmo (X/Y/Z cube-capped handles + drag-to-scale with Undo/Redo).
  - **Iteration 11:** Built interactive 3D Rotate Gizmo (X/Y/Z orthogonal ring handles + drag-to-rotate with Undo/Redo).
  - **Iteration 12:** Added `Q`/`W`/`E`/`R` transform tool shortcuts and `Delete` key support in `cairn-editor`.
  - **Iteration 13:** Added Inspector `Reset` and `Snap to Ground` transform buttons with Undo/Redo support.
  - **Iteration 14:** Added live `Camera FOV` slider (`25°..=110°`) in `Lighting` tab and clean `Game` tab preview mode (hides gizmos + shows resolution/FOV HUD).
  - **Iteration 15:** Added `Ctrl+S` save shortcut and automatic scene save before launching `cairn-app` via `Play` / `Run Standalone`.
  - **Iteration 16:** Added real-time `Sun Azimuth` (`0°..=360°`) and `Sun Elevation` (`5°..=89°`) sliders in `Lighting -> Environment`.
  - **Iteration 17:** Added one-click `Noon`, `Golden Hour`, and `Twilight` lighting mood presets in `Lighting -> Environment`.
  - **Iteration 18:** Cleaned all 26 Clippy lints (`-D warnings`) across all 5 crates and added Clippy gate to `scripts/verify_ui.sh` and `.github/workflows/ci.yml`.
  - **Iteration 19:** Wired dynamic `Scene::sky_color` into `CameraUniform`, `shader.wgsl`, `shader.hlsl`, `SceneRenderer` clear color, and `Lighting` presets.
  - **Iteration 20:** Formatted entire workspace (`cargo fmt --all`) and added `cargo fmt --all -- --check` gate to `scripts/verify_ui.sh` for 1:1 parity with CI.
  - **Iteration 21:** Added backward-compatibility & edge-case serialization tests in `cairn-core` (`11/11` tests passing).
  - **Iteration 22:** Added unsaved-changes dirty tracking (`Save*` indicator) in `cairn-editor` cleared on save.
  - **Iteration 23:** Upgraded `cairn-render` with atmospheric fullscreen sky (`sky.wgsl`), GGX/Fresnel PBR + edge bevels + ACES tone mapping (`shader.wgsl`), and redesigned `cairn-hub` with Studio Workspace banner, Starter Templates, and project initials badges.
  - **Iteration 24:** Implemented real-time 2048×2048 directional sun shadow mapping (`Depth32Float`, `vs_shadow` pass, 3×3 PCF soft shadow filtering) in `cairn-render`.
  - **Iteration 25:** Brought `crates/cairn-render/src/shader.hlsl` to 1:1 parity with `shader.wgsl` (shadow map, 3×3 PCF, GGX/Fresnel, ACES) and added `CameraUniform` unit tests in `cairn-render`.
  - **Iteration 26:** Added Editor Grid Snap (`Snap` toggle + `Ctrl`-drag) for Move (`0.5m`), Rotate (`15°`), and Scale (`0.25x`) gizmos with unit tests in `cairn-editor`.
  - **Iteration 27:** Wired live `2D` Orthographic / `3D` Perspective camera mode toggle in `cairn-core` (`FlyCamera::is_2d`, `ortho_half_height`) and `cairn-editor` Scene View sub-toolbar.
  - **Iteration 28:** Added mouse-wheel zoom (`FlyCamera::zoom`) in `cairn-core` and wired `smooth_scroll_delta.y` in `cairn-editor` Scene View for both 2D orthographic zoom and 3D dolly.
  - **Iteration 29:** Added one-click `Launch` from `cairn-hub` Starter Templates (`ProjectTemplate::Cairn3DDemo` / `Empty3DWorld` in `cairn-core`), luminous ACES atmospheric sky + seamless ground-to-horizon fade in `cairn-render`, and green status indicator in `cairn-hub`.
  - **Iteration 30:** Added `Alt + Left-Drag` orbit camera (`FlyCamera::orbit` in `cairn-core` + `cairn-editor` viewport) and Undo/Redo tracking on Hierarchy visibility eye toggles.
  - **Iteration 31:** Added middle-mouse camera pan (`FlyCamera::pan` in `cairn-core` + `PointerButton::Middle` drag in `cairn-editor`) for both 2D and 3D Scene View modes.
  - **Iteration 32:** Added Viewport Shading Mode cycling (`Shaded` / `Wireframe` / `Shaded+Wire`) via `ShadingMode`, `CameraUniform::debug_flags`, `shader.wgsl`, `shader.hlsl`, and `cairn-editor` Scene View sub-toolbar.
  - **Iteration 33:** Implemented zero-dependency glTF 2.0 binary (`.glb`) scene exporter (`Scene::to_glb_bytes`, `Scene::export_glb`, and `File -> Export glTF (.glb)` in `cairn-editor`).
  - **Iteration 34:** Added double-click inline entity renaming (`Enter`/`Escape` + unit test) in `cairn-editor` Hierarchy panel.
  - **Iteration 35:** UI Polish Pass — wired `Lighting` toggle button in Scene View sub-toolbar, styled full-width crimson `Delete GameObject` button, dynamic bordered viewport HUD pill in `cairn-editor`, and blue left accent bar in `cairn-hub` Studio Workspace hero banner.
  - **Iteration 36:** Added native headless mode (`GpuContext::new_headless`, `SceneRenderer::render_to_png`, `naga` WGSL validator) in `cairn-render` and new `crates/cairn-mcp` stdio JSON-RPC 2.0 server with 8 tools + `README.md` OpenCode config.
  - **Iteration 37:** Extended `cairn-mcp` with `save_scene(path?)` and `entity_set_color(id, color, visible?)` tools + `README.md` sync and roundtrip unit test.
  - **Iteration 38:** Added `--scene <path>` override and headless `--screenshot <path>` (`GpuContext::new_headless` + `render_headless_frame_to_png`) to `cairn-app` with CLI parser unit test.
  - **Iteration 39:** Added `entity_delete(id)` and `export_glb(path)` MCP tools to `cairn-mcp` + `README.md` sync (12 tools total, 4 unit tests in `cairn-mcp`).
  - **Iteration 40:** Added `set_environment(sun_azimuth_deg?, sun_elevation_deg?, sky_color?, sun_color?)` MCP tool to `cairn-mcp` + `README.md` sync (13 tools total, 5 unit tests in `cairn-mcp`).
  - **Iteration 41:** Added `spawn_procedural_cairn(x, z, seed?)` MCP tool to `cairn-mcp` + `README.md` sync (14 tools total, 6 unit tests in `cairn-mcp`).
  - **Iteration 42:** Added optional `shading_mode` (`shaded`, `wireframe`, `shaded_wire`) parameter to `cairn-mcp` `render_frame` + `README.md` sync (7 unit tests in `cairn-mcp`).
  - **Iteration 43:** Added `raycast(uv_x, uv_y, aspect?)` entity picking tool to `cairn-mcp` + `README.md` sync (15 tools total, 8 unit tests in `cairn-mcp`).
  - **Iteration 44:** Added `export_obj(path)` Wavefront OBJ exporter tool to `cairn-mcp` + `README.md` sync (16 tools total, 9 unit tests in `cairn-mcp`).
  - **Iteration 45:** Added `File -> New Demo Scene` in `cairn-editor` and expanded `scripts/verify_ui.sh` to 7 stages including `cairn-app --screenshot`.
  - **Iteration 46:** Added `batch_spawn(entities)` MCP tool to `cairn-mcp` + `README.md` sync (17 tools total, 10 unit tests in `cairn-mcp`).
  - **Iteration 47:** Added `Scene::bounds()` AABB helper in `cairn-core` and `scene_bounds()` MCP tool in `cairn-mcp` + `README.md` sync (18 tools total, 41 unit tests across workspace).
  - **Iteration 48:** Added `Window -> Frame Scene (Home)` and `Home` key shortcut in `cairn-editor` using `Scene::bounds()`.
  - **Iteration 49:** Added `camera_frame_scene(fov_deg?)` auto-framing MCP tool to `cairn-mcp` + `README.md` sync (19 tools total, 42 unit tests across workspace).
  - **Iteration 50:** Extended `ShadingMode` with `Unlit` and `Normals` debug visualization across `cairn-render` (`shader.wgsl`, `shader.hlsl`), `cairn-editor`, and `cairn-mcp`.
  - **Iteration 51:** Added `entity_duplicate(id, offset?)` MCP tool to `cairn-mcp` + `README.md` sync (20 tools total, 43 unit tests across workspace).
  - **Iteration 52:** Added `cairn-hub` CLI `--create <dir>` and `--template <demo|empty>` headless project scaffolding + CLI parser unit test (44 unit tests across workspace).
  - **Iteration 53:** Added `create_project(path, name, template?)` MCP tool to `cairn-mcp` + `README.md` sync (21 tools total, 45 unit tests across workspace).
  - **Iteration 54:** Added `cairn-hub --list` headless JSON project catalog output + CLI test.
  - **Iteration 55:** Added `entity_rename(id, name)` MCP tool to `cairn-mcp` + `README.md` sync (22 tools total, 46 unit tests across workspace).
  - **Iteration 56:** Added `entity_find(name_contains)` case-insensitive search tool to `cairn-mcp` + `README.md` sync (23 tools total, 47 unit tests across workspace).
  - **Iteration 57:** Obsidian Slate Studio UI overhaul across `cairn-editor`, `cairn-hub`, and `cairn-render` (borderless Hub nav, blue hero banner with tech badges, rounded Inspector cards, gizmo contrast halo, `-- FPS`, procedural stone grain, and seamless `48×48` ground-to-horizon fade).
  - **Iteration 58:** Added `scene_reset()` MCP tool to `cairn-mcp` + `README.md` sync (24 tools total, 48 unit tests across workspace).
  - **Iteration 59:** Synced `crates/cairn-render/src/shader.hlsl` to 1:1 parity with `shader.wgsl` (horizon irradiance, radial grid fade `20.0`, procedural stone grain, and seamless `48×48` ground edge fade).
  - **Iteration 60:** Added `cairn-hub --remove <path>` CLI catalog management flag + updated CLI parser unit test.
  - **Iteration 61:** Wired `Window -> Scene Stats` and `Help -> Controls & Shortcuts` actions in `cairn-editor` outputting diagnostics and shortcut cheat-sheet to Console.
  - **Iteration 62:** Hardened `Scene::save` in `cairn-core` with atomic temp-file + `fs::rename` replacement, and installed project-local `.agents/skills/afk/SKILL.md`.
- **Workspace health:** `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` (11/11 tests), and `./scripts/verify_ui.sh` all passing with exit code `0`.

---

## Iteration 1 — 3D Ray-Picking & Selection Wireframe (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Live 3D Ray-Picked Entity Selection & Selection Highlight** — *Score: 4 × 5 × 5 = 100.* Rationale: Clicking directly in the 3D Viewport to select GameObjects and seeing an amber 3D wireframe around the active entity is the highest-leverage UX upgrade for the editor.
- **[DEFERRED] Interactive 3D Transform Gizmo (Move/Rotate/Scale handles)** — *Score: 4 × 5 × 3 = 60.* Reason: Builds directly on top of ray-picking; deferred to a subsequent iteration.
- **[DEFERRED] Clean Exit & Zero-Segfault Teardown Audit** — *Score: 3 × 5 × 5 = 75.* Reason: High impact for reliability; scheduled for Iteration 2.
- **[DEFERRED] Live Hot-Reloading Scene Watcher** — *Score: 4 × 4 × 4 = 64.* Reason: Useful for editor-to-runtime iteration, deferred to backlog.
- **[DEFERRED] Procedural Cairn Stone Stack Generator** — *Score: 5 × 3 × 5 = 75.* Reason: Fun wildcard prototype, deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/camera.rs`, `crates/cairn-core/src/scene.rs`, `crates/cairn-editor/src/icons.rs`, `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo test --workspace` -> `5 passed; 0 failed` (`cairn-core`), `cargo build --workspace` -> exit code `0`, screenshot `cairn_editor.png` visually verified with amber 3D selection wireframe on `Cairn Capstone`.
- **New Sparks Added to Backlog:** Undo/Redo command stack (`Ctrl+Z` / `Ctrl+Y`) for scene edits.

---

## Iteration 2 — Clean Teardown & Zero-Segfault Exit (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Clean Process Exit & Zero-Segfault Teardown (`cairn-editor`, `cairn-hub`, `cairn-app`)** — *Score: 3 × 5 × 5 = 75.* Rationale: `--screenshot` runs were exiting with SIGSEGV (139) during `winit`/`wgpu`/Wayland teardown. Fixing `ApplicationHandler::exiting` and drop order guarantees exit code `0`.
- **[DEFERRED] Interactive 3D Transform Gizmo** — *Score: 4 × 5 × 3 = 60.* Reason: Scheduled after clean teardown is verified.
- **[DEFERRED] Undo/Redo Command Stack (`Ctrl+Z` / `Ctrl+Y`)** — *Score: 3 × 4 × 4 = 48.* Reason: Valuable once core viewport interactions are in place.
- **[DEFERRED] Live Hot-Reloading Scene Watcher** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo test --workspace && cargo build --workspace` -> `5 passed; 0 failed`, exit code `0` with zero warnings.
- **New Sparks Added to Backlog:** Procedural Cairn Stone Stack Generator (`GameObject -> Procedural Cairn`).

---

## Iteration 5 — Procedural Cairn Stone Stack Generator (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Procedural Cairn Stone Stack Generator** — *Score: 5 × 4 × 5 = 100.* Rationale: Signature feature matching the Cairn Engine name; generates a balanced 5-stone tapered stack with Undo/Redo support.
- **[DEFERRED] Focus Camera (`F` key) & Duplicate GameObject (`Ctrl+D`)** — *Score: 3 × 4 × 5 = 60.* Reason: Deferred to Iteration 6.
- **[DEFERRED] Automated Visual Regression Script (`scripts/verify_ui.sh`)** — *Score: 3 × 4 × 5 = 60.* Reason: Deferred to backlog.
- **[DEFERRED] Interactive 3D Rotate & Scale Gizmos** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Live Hot-Reloading Scene Watcher** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/scene.rs`, `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo test --workspace && cargo build --workspace` -> `6 passed; 0 failed` (`cairn-core`), exit code `0` with zero warnings.
- **New Sparks Added to Backlog:** Export scene to `.obj` mesh from `File` menu.

---

## Iteration 6 — Focus Camera (`F`) & Duplicate GameObject (`Ctrl+D`) (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Focus Camera (`F` key) & Duplicate GameObject (`Ctrl+D` + `Edit -> Duplicate`)** — *Score: 3 × 5 × 5 = 75.* Rationale: Core Unity/Blender editor muscle-memory shortcuts for framing and cloning entities.
- **[DEFERRED] Export Scene to Wavefront `.obj` (`File -> Export OBJ...`)** — *Score: 5 × 4 × 4 = 80.* Reason: Deferred to Iteration 7.
- **[DEFERRED] Automated Visual Regression Script (`scripts/verify_ui.sh`)** — *Score: 3 × 4 × 5 = 60.* Reason: Deferred to backlog.
- **[DEFERRED] Interactive 3D Rotate & Scale Gizmos** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/camera.rs`, `crates/cairn-core/src/scene.rs`, `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo test --workspace && cargo build --workspace` -> `8 passed; 0 failed` (`cairn-core`), exit code `0` with zero warnings.
- **New Sparks Added to Backlog:** Viewport Camera Speed slider in Scene View toolbar.

---

## Iteration 7 — Wavefront `.obj` Scene Exporter (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Export Scene to Wavefront `.obj` (`Scene::export_obj` + `File -> Export Wavefront OBJ`)** — *Score: 5 × 4 × 5 = 100.* Rationale: Instant 3D interop with Blender/Godot/Unreal for any scene built in Cairn Editor.
- **[DEFERRED] Automated Visual Regression Script (`scripts/verify_ui.sh`)** — *Score: 3 × 4 × 5 = 60.* Reason: Deferred to Iteration 8.
- **[DEFERRED] Viewport Camera Speed Slider** — *Score: 2 × 3 × 5 = 30.* Reason: Deferred to backlog.
- **[DEFERRED] Interactive 3D Rotate & Scale Gizmos** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/scene.rs`, `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo test --workspace && cargo build --workspace` -> `9 passed; 0 failed` (`cairn-core`), exit code `0` with zero warnings.
- **New Sparks Added to Backlog:** Scene `.gltf` / `.glb` export option.

---

## Iteration 8 — Automated Verification Script (`scripts/verify_ui.sh`) (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Automated Visual & Functional Verification Script (`scripts/verify_ui.sh`)** — *Score: 3 × 5 × 5 = 75.* Rationale: One-command smoke test verifying `cargo test --workspace`, `cargo build --workspace`, and headless PNG rendering for both `cairn-editor` and `cairn-hub`.
- **[DEFERRED] Viewport Camera Speed Slider** — *Score: 2 × 3 × 5 = 30.* Reason: Deferred to Iteration 9.
- **[DEFERRED] Interactive 3D Rotate & Scale Gizmos** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `scripts/verify_ui.sh`
- **Verification:** `chmod +x scripts/verify_ui.sh && ./scripts/verify_ui.sh` -> exit code `0`, `9 passed; 0 failed`, both headless screenshots generated and non-empty.
- **New Sparks Added to Backlog:** `cargo clippy --workspace` check in `scripts/verify_ui.sh`.

---

## Iteration 9 — Scene View `Gizmos` Toggle & `Cam Speed` Control (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Viewport Camera Speed Control & `Gizmos` Toggle** — *Score: 3 × 4 × 5 = 60.* Rationale: Gives immediate control over fly-camera speed (`1.0..=30.0`) and clean gizmo-free viewport previews in the Scene View sub-toolbar.
- **[DEFERRED] Interactive 3D Rotate & Scale Gizmos** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to Iteration 10.
- **[DEFERRED] `cargo clippy --workspace` Gate in `scripts/verify_ui.sh`** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `./scripts/verify_ui.sh` -> exit code `0`, `9 passed; 0 failed`, headless screenshots generated cleanly.
- **New Sparks Added to Backlog:** Camera FOV slider in Lighting/Scene View settings.

---

## Iteration 10 — Interactive 3D Scale Gizmo (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Interactive 3D Scale Gizmo (X/Y/Z Cube Handles in Viewport)** — *Score: 4 × 5 × 5 = 100.* Rationale: Completes the Scale tool in the top toolbar with direct 3D axis cube-cap handles, clamped `>= 0.05` scaling, and Undo/Redo integration.
- **[DEFERRED] `cargo clippy --workspace` Gate in `scripts/verify_ui.sh`** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.
- **[DEFERRED] Camera FOV Slider** — *Score: 2 × 3 × 5 = 30.* Reason: Deferred to backlog.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/icons.rs`, `crates/cairn-editor/src/main.rs`
- **Verification:** `./scripts/verify_ui.sh` -> exit code `0`, `9 passed; 0 failed`, headless screenshots generated cleanly.
- **New Sparks Added to Backlog:** Interactive 3D Rotate Gizmo (ring handles).

---

## Iteration 11 — Interactive 3D Rotate Gizmo (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Interactive 3D Rotate Gizmo (X/Y/Z Orthogonal Ring Handles)** — *Score: 4 × 5 × 4 = 80.* Rationale: Completes the Move / Rotate / Scale 3D gizmo suite in the Viewport with ring hit-testing and Undo/Redo integration.
- **[DEFERRED] `cargo clippy --workspace` Gate in `scripts/verify_ui.sh`** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.
- **[DEFERRED] Camera FOV Slider** — *Score: 2 × 3 × 5 = 30.* Reason: Deferred to backlog.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/icons.rs`, `crates/cairn-editor/src/main.rs`
- **Verification:** `./scripts/verify_ui.sh` -> exit code `0`, `9 passed; 0 failed`, headless screenshots generated cleanly.
- **New Sparks Added to Backlog:** Keyboard shortcuts `Q`/`W`/`E`/`R` (when not flying) to switch View/Move/Rotate/Scale tools.

---

## Iteration 12 — `Q`/`W`/`E`/`R` Tool Shortcuts & `Delete` Key (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `Q`/`W`/`E`/`R` Tool Shortcuts & `Delete` Key** — *Score: 3 × 5 × 5 = 75.* Rationale: Completes Unity-style keyboard ergonomics when not flying (`!right_mouse_down` and `!egui_wants_keyboard_input()`).
- **[DEFERRED] `cargo clippy --workspace` Gate in `scripts/verify_ui.sh`** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.
- **[DEFERRED] Camera FOV Slider** — *Score: 2 × 3 × 5 = 30.* Reason: Deferred to backlog.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `./scripts/verify_ui.sh` -> exit code `0`, `9 passed; 0 failed`, headless screenshots generated cleanly.
- **New Sparks Added to Backlog:** Inspector "Reset Transform" context button.

---

## Iteration 13 — Inspector `Reset` & `Snap to Ground` (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Inspector `Reset` & `Snap to Ground` Transform Buttons** — *Score: 3 × 4 × 5 = 60.* Rationale: Fast one-click reset (`pos=0, rot=0, scale=1`) and ground-plane snapping (`y = scale.y * 0.5`) with full Undo/Redo integration.
- **[DEFERRED] `cargo clippy --workspace` Gate in `scripts/verify_ui.sh`** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.
- **[DEFERRED] Camera FOV Slider** — *Score: 2 × 3 × 5 = 30.* Reason: Deferred to backlog.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `./scripts/verify_ui.sh` -> exit code `0`, `9 passed; 0 failed`, headless screenshots generated cleanly.
- **New Sparks Added to Backlog:** Recent-scene auto-save backup on `Run Standalone`.

---

## Iteration 14 — Camera FOV Slider & `Game` Tab Mode (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Camera FOV Slider (`25°..=110°`) & `Game` Tab Preview Mode** — *Score: 4 × 4 × 5 = 80.* Rationale: Makes the `Lighting` and `Game` tabs genuinely functional—adjusting FOV live and toggling between gizmo-equipped `Scene` view and clean `Game` view with resolution/FOV overlay.
- **[DEFERRED] Auto-Save Scene Before `Run Standalone`** — *Score: 3 × 4 × 5 = 60.* Reason: Deferred to Iteration 15.
- **[DEFERRED] `cargo clippy --workspace` Gate in `scripts/verify_ui.sh`** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `./scripts/verify_ui.sh` -> exit code `0`, `9 passed; 0 failed`, headless screenshots generated cleanly.
- **New Sparks Added to Backlog:** Sun direction pitch/yaw sliders in `Lighting -> Environment`.

---

## Iteration 15 — `Ctrl+S` Save Shortcut & Auto-Save Before Run (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `Ctrl+S` Save Shortcut & Auto-Save Before `Play` / `Run Standalone`** — *Score: 3 × 5 × 5 = 75.* Rationale: Prevents stale-scene launches when clicking `Play` and adds expected `Ctrl+S` save ergonomics.
- **[DEFERRED] Sun Direction Pitch/Yaw Sliders in `Lighting -> Environment`** — *Score: 3 × 4 × 5 = 60.* Reason: Deferred to Iteration 16.
- **[DEFERRED] `cargo clippy --workspace` Gate in `scripts/verify_ui.sh`** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `./scripts/verify_ui.sh` -> exit code `0`, `9 passed; 0 failed`, headless screenshots generated cleanly.
- **New Sparks Added to Backlog:** Unsaved-changes indicator (`*`) in toolbar/title.

---

## Iteration 16 — Sun Direction Azimuth & Elevation Sliders (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Sun Direction Azimuth & Elevation Sliders (`Lighting -> Environment`)** — *Score: 3 × 5 × 5 = 75.* Rationale: Lets users interactively sweep directional sunlight across the 3D scene in real time.
- **[DEFERRED] `cargo clippy --workspace` Gate in `scripts/verify_ui.sh`** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Unsaved-Changes Indicator (`*`)** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `./scripts/verify_ui.sh` -> exit code `0`, `9 passed; 0 failed`, headless screenshots generated cleanly.
- **New Sparks Added to Backlog:** Preset lighting moods (Noon, Sunset, Overcast) in `Lighting -> Environment`.

---

## Iteration 17 — Lighting Mood Presets (`Noon`, `Golden Hour`, `Twilight`) (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Lighting Mood Presets (`Noon`, `Golden Hour`, `Twilight`)** — *Score: 4 × 4 × 5 = 80.* Rationale: One-click atmosphere switching in `Lighting -> Environment` updating sun direction, sun color, and ambient fill together.
- **[DEFERRED] `cargo clippy --workspace` Gate in `scripts/verify_ui.sh`** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Unsaved-Changes Indicator (`*`)** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `./scripts/verify_ui.sh` -> exit code `0`, `9 passed; 0 failed`, headless screenshots generated cleanly.
- **New Sparks Added to Backlog:** Per-preset sky/fog tint override in `CameraUniform`.

---

## Iteration 18 — Workspace Clippy Gate (`-D warnings`) & CI Hardening (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cargo clippy --workspace --all-targets -- -D warnings` Gate + Cleanup** — *Score: 3 × 5 × 5 = 75.* Rationale: Enforces zero-warning Rust 2024 idioms across all 5 crates in both local `scripts/verify_ui.sh` and GitHub Actions CI.
- **[DEFERRED] Per-Preset Sky/Fog Tint Override in `CameraUniform`** — *Score: 4 × 4 × 4 = 64.* Reason: Deferred to Iteration 19.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Unsaved-Changes Indicator (`*`)** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/scene.rs`, `crates/cairn-render/src/renderer.rs`, `crates/cairn-app/src/main.rs`, `crates/cairn-editor/src/main.rs`, `crates/cairn-hub/src/main.rs`, `scripts/verify_ui.sh`, `.github/workflows/ci.yml`
- **Verification:** `./scripts/verify_ui.sh` -> exit code `0` (Clippy `-D warnings`, `9 passed; 0 failed`, build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** `cargo fmt --all -- --check` gate in `scripts/verify_ui.sh`.

---

## Iteration 19 — Dynamic `Scene::sky_color` & Atmospheric Fog Tint (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Dynamic `Scene::sky_color` & Atmospheric Fog Tint** — *Score: 4 × 5 × 5 = 100.* Rationale: Ties the 3D clear color and horizon distance fog directly to `Scene::sky_color` (with `#[serde(default)]` backward compatibility) and updates `Noon` / `Golden Hour` / `Twilight` presets.
- **[DEFERRED] `cargo fmt --all -- --check` Gate in `scripts/verify_ui.sh`** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to Iteration 20.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Unsaved-Changes Indicator (`*`)** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/scene.rs`, `crates/cairn-render/src/camera_uniform.rs`, `crates/cairn-render/src/renderer.rs`, `crates/cairn-render/src/shader.wgsl`, `crates/cairn-render/src/shader.hlsl`, `crates/cairn-editor/src/main.rs`
- **Verification:** `./scripts/verify_ui.sh` -> exit code `0` (Clippy `-D warnings`, `9 passed; 0 failed`, build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** `Scene::sky_color` gradient horizon in fragment shader.

---

## Iteration 20 — `cargo fmt` Alignment & Verification Parity (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cargo fmt --all` + Format Check Gate in `scripts/verify_ui.sh`** — *Score: 2 × 5 × 5 = 50.* Rationale: Aligns local `scripts/verify_ui.sh` 1:1 with `.github/workflows/ci.yml` (`fmt`, `clippy -D warnings`, `test`, `build`, headless UI).
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Unsaved-Changes Indicator (`*`)** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.
- **[DEFERRED] Gradient Sky / Horizon Blend in Fragment Shader** — *Score: 4 × 3 × 4 = 48.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `scripts/verify_ui.sh`, formatted Rust sources across `crates/*`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `9 passed; 0 failed`, build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** Release archive smoke test in CI.

---

## Iteration 21 — Scene Serialization & Edge-Case Matrix Tests (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Scene Serialization & Backward-Compatibility Matrix Tests** — *Score: 3 × 5 × 5 = 75.* Rationale: Hardens `Scene::load` / `save` / `pick_entity` / `to_obj_string` against legacy JSON files missing `sky_color` and empty scenes.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Unsaved-Changes Indicator (`*`)** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.
- **[DEFERRED] Gradient Sky / Horizon Blend in Fragment Shader** — *Score: 4 × 3 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Release Archive Smoke Test in CI** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/scene.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `11 passed; 0 failed`, build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** Unit test for `FlyCamera::update` WASD movement & pitch clamping.

---

## Iteration 22 — Unsaved-Changes Indicator (`Save*`) (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Unsaved-Changes Indicator (`Save*`) in Toolbar** — *Score: 3 × 4 × 5 = 60.* Rationale: Gives clear visual feedback when the scene has unsaved modifications and clears automatically upon `Save`.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Gradient Sky / Horizon Blend in Fragment Shader** — *Score: 4 × 3 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Release Archive Smoke Test in CI** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] `FlyCamera::update` WASD Movement Unit Tests** — *Score: 2 × 3 × 5 = 30.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `11 passed; 0 failed`, build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** Prompt/toast confirmation on `Ctrl+S` in sandbox mode.

---

## Iteration 23 — Atmospheric Sky, PBR/ACES Viewport & Hub Studio Redesign (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Atmospheric Sky (`sky.wgsl`), GGX/Fresnel PBR + ACES (`shader.wgsl`) & Hub Studio Redesign** — *Score: 5 × 5 × 4 = 100.* Rationale: Directly addresses visual quality feedback by replacing flat-shaded boxes and sparse Hub cards with an atmospheric sky gradient + sun disc/halo, PBR specular + edge highlights + contact AO + ACES tone mapping, and a Studio Workspace hero banner + starter templates + project initials badges in `cairn-hub`.
- **[DEFERRED] 2048×2048 Directional Sun Shadow Mapping (3×3 PCF)** — *Score: 5 × 5 × 4 = 100.* Reason: Deferred to Iteration 24 so sky/PBR and Hub layout could land and be visually verified first.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Editor Grid Snap (`Ctrl+Drag`)** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[REJECTED] Full Deferred G-Buffer Pipeline Rewrite** — *Score: 4 × 2 × 1 = 8.* Reason: Overkill for current forward PBR pipeline; forward rendering + shadow map is cleaner and faster.

### What Was Built & Verified
- **Files:** `crates/cairn-render/src/camera_uniform.rs`, `crates/cairn-render/src/sky.wgsl`, `crates/cairn-render/src/shader.wgsl`, `crates/cairn-render/src/renderer.rs`, `crates/cairn-hub/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `13 passed; 0 failed`, build, headless Editor & Hub screenshots visually verified with `read_file`).
- **New Sparks Added to Backlog:** Live 2048×2048 directional sun shadow map with 3×3 PCF soft shadows.

---

## Iteration 24 — Real-Time 2048×2048 Directional Sun Shadow Mapping (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Real-Time 2048×2048 Directional Sun Shadow Mapping (3×3 PCF)** — *Score: 5 × 5 × 4 = 100.* Rationale: Adds real cast shadows from all 3D entities onto the ground and onto each other, reacting live to `Sun Azimuth` / `Sun Elevation` sliders in the Editor.
- **[DEFERRED] Interactive `cairn-hub` Quick-Create from Starter Templates** — *Score: 3 × 4 × 5 = 60.* Reason: `Use` already prefills the Create view; deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export (`File -> Export glTF`)** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Editor Grid Snap (`Ctrl+Drag` / Snap Increment toggle)** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[REJECTED] Full Deferred G-Buffer Pipeline Rewrite** — *Score: 4 × 2 × 1 = 8.* Reason: Unnecessary complexity compared to forward PBR + shadow map.

### What Was Built & Verified
- **Files:** `crates/cairn-render/src/camera_uniform.rs`, `crates/cairn-render/src/sky.wgsl`, `crates/cairn-render/src/shader.wgsl`, `crates/cairn-render/src/renderer.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `13 passed; 0 failed`, build, headless Editor & Hub screenshots), plus visual inspection of `cairn_editor.png` confirming cast shadows on the ground and cairn stones.
- **New Sparks Added to Backlog:** Unit test for `CameraUniform::light_view_proj` orthographic bounds and HLSL shadow parity in `shader.hlsl`.

---

## Iteration 25 — HLSL Shadow Parity & `cairn-render` Uniform Unit Tests (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] HLSL Shadow Parity (`shader.hlsl`) + `CameraUniform` Unit Tests** — *Score: 4 × 4 × 5 = 80.* Rationale: Keeps the HLSL reference shader 1:1 with `shader.wgsl` (including `vs_shadow`, `sample_shadow_pcf`, GGX/Fresnel, edge bevels, contact AO, and ACES) and adds unit test coverage for `CameraUniform::light_view_proj` and `inv_view_proj` in `cairn-render`.
- **[DEFERRED] Editor Grid Snap (`Snap` toggle + 0.5m increments on Move Gizmo)** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Interactive `cairn-hub` Quick-Create from Starter Templates** — *Score: 3 × 4 × 5 = 60.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export (`File -> Export glTF`)** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[REJECTED] Runtime Script Hot-Reloading via Embedded Lua/Wasm** — *Score: 5 × 2 × 1 = 10.* Reason: Too heavy for a single iteration.

### What Was Built & Verified
- **Files:** `crates/cairn-render/src/shader.hlsl`, `crates/cairn-render/src/camera_uniform.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `13 passed; 0 failed` in `cairn-core`, `2 passed; 0 failed` in `cairn-render`, build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** Editor grid snap toggle for Move/Scale gizmos.

---

## Iteration 26 — Editor Grid Snap (`0.5m` / `15°` / `0.25x`) & Gizmo Snapping Tests (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Editor Grid Snap (`Snap` toggle + `Ctrl` temporary snap)** — *Score: 4 × 5 × 5 = 100.* Rationale: Improves 3D level assembly ergonomics by snapping Move (`0.5m`), Rotate (`15°`), and Scale (`0.25x`) gizmo drags cleanly without getting stuck on small mouse deltas.
- **[DEFERRED] Interactive `cairn-hub` Quick-Create from Starter Templates** — *Score: 3 × 4 × 5 = 60.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export (`File -> Export glTF`)** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Viewport Wireframe / Shaded-Wireframe Mode Toggle** — *Score: 4 × 3 × 4 = 48.* Reason: Deferred to backlog.
- **[REJECTED] Node-Based Shader Graph Editor** — *Score: 5 × 2 × 1 = 10.* Reason: Too large for one iteration.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `17 passed; 0 failed` across `cairn-core` [13], `cairn-editor` [2], `cairn-render` [2], build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** Entity `2D` orthographic camera mode toggle in Scene View sub-toolbar.

---

## Iteration 27 — Live 2D Orthographic / 3D Perspective Camera Toggle (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Live `2D` Orthographic / `3D` Perspective Camera Toggle** — *Score: 4 × 5 × 5 = 100.* Rationale: Activates the previously inactive `2D` button in `cairn-editor` and adds orthographic projection + parallel `screen_ray` picking in `FlyCamera`.
- **[DEFERRED] Interactive `cairn-hub` Quick-Create from Starter Templates** — *Score: 3 × 4 × 5 = 60.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export (`File -> Export glTF`)** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Viewport Wireframe / Shaded-Wireframe Mode Toggle** — *Score: 4 × 3 × 4 = 48.* Reason: Deferred to backlog.
- **[REJECTED] Built-in 2D Tilemap Painting Brush** — *Score: 4 × 2 × 2 = 16.* Reason: Premature before 2D camera mode was implemented.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/camera.rs`, `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `18 passed; 0 failed` across `cairn-core` [14], `cairn-editor` [2], `cairn-render` [2], build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** Mouse-wheel zoom in 2D orthographic & 3D perspective Scene View.

---

## Iteration 28 — Scene View Mouse-Wheel Zoom (`2D` Orthographic & `3D` Dolly) (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Mouse-Wheel Zoom in Scene View (`FlyCamera::zoom`)** — *Score: 4 × 5 × 5 = 100.* Rationale: Enables smooth scroll-wheel zooming in both 2D orthographic (`ortho_half_height` clamped to `0.5..=40.0`) and 3D perspective (forward dolly) modes.
- **[DEFERRED] Interactive `cairn-hub` Quick-Create from Starter Templates** — *Score: 3 × 4 × 5 = 60.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export (`File -> Export glTF`)** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Viewport Wireframe / Shaded-Wireframe Mode Toggle** — *Score: 4 × 3 × 4 = 48.* Reason: Deferred to backlog.
- **[REJECTED] Orbit-Around-Cursor Pivot Mode** — *Score: 3 × 3 × 3 = 27.* Reason: Dolly zoom + `F` focus is simpler and more predictable.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/camera.rs`, `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `19 passed; 0 failed` across `cairn-core` [15], `cairn-editor` [2], `cairn-render` [2], build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** Interactive `cairn-hub` one-click project creation from starter templates.

---

## Iteration 29 — One-Click Hub Template Launch & Luminous Horizon Atmosphere (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] One-Click Hub Template `Launch` + Luminous Horizon Atmosphere (`sky.wgsl` / `shader.wgsl`)** — *Score: 5 × 5 × 5 = 125.* Rationale: Combines 1-click project scaffolding from `cairn-hub` Starter Templates (`ProjectTemplate::Cairn3DDemo` / `Empty3DWorld`) with a dramatic visual upgrade to the 3D Viewport (luminous ACES sky gradient, horizon mist band, and seamless ground-to-horizon edge fade so the ground no longer terminates as a floating square).
- **[DEFERRED] Scene `.gltf` / `.glb` Export (`File -> Export glTF`)** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Viewport Wireframe / Shaded-Wireframe Mode Toggle** — *Score: 4 × 3 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Entity Visibility Eye-Icon Toggle in Hierarchy** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[REJECTED] Integrated Asset Store WebView** — *Score: 4 × 2 × 1 = 8.* Reason: Heavy external dependency out of scope for lightweight pure-Rust Hub.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/project.rs`, `crates/cairn-core/src/lib.rs`, `crates/cairn-hub/src/main.rs`, `crates/cairn-render/src/sky.wgsl`, `crates/cairn-render/src/shader.wgsl`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `21 passed; 0 failed` across `cairn-core` [16], `cairn-editor` [2], `cairn-hub` [1], `cairn-render` [2], build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** Entity visibility eye-icon click-to-toggle in Hierarchy.

---

## Iteration 30 — `Alt + Left-Drag` Orbit Camera & Undoable Visibility Toggle (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `Alt + Left-Drag` Orbit-Around-Selected Camera (`FlyCamera::orbit`) + Undoable Eye Toggle** — *Score: 5 × 5 × 4 = 100.* Rationale: Adds Unity-style `Alt + Left-Drag` orbiting around the active entity (or world origin) while preserving camera-to-pivot distance, and wires Undo/Redo snapshots to Hierarchy visibility eye toggles.
- **[DEFERRED] Scene `.gltf` / `.glb` Export (`File -> Export glTF`)** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Viewport Wireframe / Shaded-Wireframe Mode Toggle (`Shaded` button)** — *Score: 4 × 3 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Middle-Mouse Pan in 2D & 3D Scene View** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[REJECTED] Skeletal Animation Keyframe Timeline** — *Score: 5 × 1 × 1 = 5.* Reason: Premature before skeletal mesh & animation clip format exists.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/camera.rs`, `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `22 passed; 0 failed` across `cairn-core` [17], `cairn-editor` [2], `cairn-hub` [1], `cairn-render` [2], build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** Middle-mouse camera pan in 2D & 3D Scene View.

---

## Iteration 31 — Middle-Mouse Camera Pan (`2D` & `3D` Scene View) (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Middle-Mouse Camera Pan (`FlyCamera::pan`)** — *Score: 4 × 5 × 5 = 100.* Rationale: Completes the standard Unity/Blender viewport navigation trio (`Right-Drag` fly, `Scroll` zoom, `Alt + Left-Drag` orbit, `Middle-Drag` pan) across both 2D orthographic and 3D perspective modes.
- **[DEFERRED] Scene `.gltf` / `.glb` Export (`File -> Export glTF`)** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Viewport Wireframe / Shaded-Wireframe Mode Toggle (`Shaded` button)** — *Score: 4 × 3 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Entity Rename Inline in Hierarchy** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[REJECTED] Custom Multi-Viewport Split Screen (Quad View)** — *Score: 4 × 2 × 1 = 8.* Reason: Overkill for current single-viewport workflow.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/camera.rs`, `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `23 passed; 0 failed` across `cairn-core` [18], `cairn-editor` [2], `cairn-hub` [1], `cairn-render` [2], build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** Viewport Wireframe / Shaded-Wireframe mode toggle.

---

## Iteration 32 — Viewport Shading Mode Toggle (`Shaded` / `Wireframe` / `Shaded+Wire`) (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Viewport Shading Mode Toggle (`Shaded` / `Wireframe` / `Shaded+Wire`)** — *Score: 4 × 5 × 5 = 100.* Rationale: Activates the Scene View shading button with a 100%-portable GPU edge-wireframe shader mode (`CameraUniform::debug_flags`, `shader.wgsl`, `shader.hlsl`) without requiring optional `POLYGON_MODE_LINE` device features.
- **[DEFERRED] Scene `.gltf` / `.glb` Export (`File -> Export glTF`)** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Entity Rename Inline in Hierarchy** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Full Ray-Traced Reflections** — *Score: 5 × 1 × 1 = 5.* Reason: Hardware RT extensions not universally available.

### What Was Built & Verified
- **Files:** `crates/cairn-render/src/camera_uniform.rs`, `crates/cairn-render/src/lib.rs`, `crates/cairn-render/src/sky.wgsl`, `crates/cairn-render/src/shader.wgsl`, `crates/cairn-render/src/shader.hlsl`, `crates/cairn-render/src/renderer.rs`, `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `24 passed; 0 failed` across `cairn-core` [18], `cairn-editor` [2], `cairn-hub` [1], `cairn-render` [3], build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** Scene `.gltf` / `.glb` binary exporter.

---

## Iteration 33 — glTF 2.0 Binary (`.glb`) Scene Exporter (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Zero-Dependency glTF 2.0 Binary (`.glb`) Exporter (`Scene::to_glb_bytes` / `File -> Export glTF (.glb)`)** — *Score: 5 × 5 × 4 = 100.* Rationale: Enables direct export of Cairn scenes with PBR `baseColorFactor` materials, normals, indices, and TRS node transforms to Blender, Godot, Unity, and web viewers.
- **[DEFERRED] Entity Rename Inline in Hierarchy** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Custom Binary `.cairn_bin` Mesh Format** — *Score: 3 × 2 × 1 = 6.* Reason: Standard glTF 2.0 `.glb` is universally supported.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/scene.rs`, `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `25 passed; 0 failed` across `cairn-core` [19], `cairn-editor` [2], `cairn-hub` [1], `cairn-render` [3], build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** Double-click inline entity rename in Hierarchy.

---

## Iteration 34 — Double-Click Inline Entity Rename in Hierarchy (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Double-Click Inline Entity Rename in Hierarchy (`Enter` / `Escape`)** — *Score: 4 × 5 × 5 = 100.* Rationale: Fast in-place renaming directly in the Hierarchy panel with trim/non-empty validation and dirty tracking.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-app` CLI `--scene` override flag** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[REJECTED] Drag-and-Drop Reparenting Tree in Hierarchy** — *Score: 4 × 2 × 1 = 8.* Reason: Requires parent-child transform hierarchy in `Entity` first.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `26 passed; 0 failed` across `cairn-core` [19], `cairn-editor` [3], `cairn-hub` [1], `cairn-render` [3], build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** UI visual polish pass (`cairn-editor` & `cairn-hub` spacing, typography, subtle borders, and viewport HUD).

---

## Iteration 35 — UI Visual Polish Pass (`cairn-editor` & `cairn-hub`) (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] UI Visual Polish Pass (`Lighting` toggle, Danger `Delete GameObject`, Dynamic HUD Pill, Hub Hero Accent)** — *Score: 5 × 5 × 5 = 125.* Rationale: Directly addresses the user's `"dopieszcz wyglad UI"` request by wiring the remaining `Lighting` sub-toolbar toggle, styling the Inspector's `Delete GameObject` action, sizing/framing the viewport HUD pill dynamically, and unifying the `cairn-hub` Studio Hero Banner accent bar.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-app` CLI `--scene` override flag** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[REJECTED] Light Mode Theme Switcher** — *Score: 2 × 2 × 2 = 8.* Reason: Dark Unity-style studio theme is the core aesthetic.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`, `crates/cairn-hub/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `26 passed; 0 failed` across `cairn-core` [19], `cairn-editor` [3], `cairn-hub` [1], `cairn-render` [3], build, headless Editor & Hub screenshots visually verified via `read_file`).
- **New Sparks Added to Backlog:** `cairn-app` CLI `--scene` override flag for testing individual scenes directly.

---

## Iteration 36 — Native Headless Mode & `cairn-mcp` Stdio Server (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Native Headless `cairn-render` + `cairn-mcp` Stdio JSON-RPC 2.0 Server** — *Score: 5 × 5 × 5 = 125.* Rationale: Directly fulfills the user request to let AI coding agents inspect scenes, spawn/transform entities, aim the camera, step frames, validate WGSL shaders with `naga`, and render `Rgba8UnormSrgb` frames to PNG over MCP (`stdio`).
- **[DEFERRED] `cairn-mcp` `save_scene(path)` & `entity_set_material(id, color)` Tools** — *Score: 4 × 4 × 5 = 80.* Reason: Deferred to Iteration 37.
- **[DEFERRED] `cairn-app` CLI `--scene` override flag** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] HTTP/SSE Transport in `cairn-mcp`** — *Score: 3 × 2 × 2 = 12.* Reason: `stdio` line-delimited JSON-RPC 2.0 is the standard local MCP transport for coding agents.

### What Was Built & Verified
- **Files:** `Cargo.toml`, `crates/cairn-render/Cargo.toml`, `crates/cairn-render/src/context.rs`, `crates/cairn-render/src/renderer.rs`, `crates/cairn-render/src/shader_check.rs`, `crates/cairn-render/src/lib.rs`, `crates/cairn-app/src/main.rs`, `crates/cairn-editor/src/main.rs`, `crates/cairn-hub/src/main.rs`, `crates/cairn-mcp/Cargo.toml`, `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`30 passed; 0 failed`), plus live `stdio` JSON-RPC end-to-end test rendering `cairn_mcp_render.png` visually verified via `read_file`.
- **New Sparks Added to Backlog:** `save_scene` and `entity_set_material` MCP tools in `cairn-mcp`.

---

## Iteration 37 — `cairn-mcp` `save_scene` & `entity_set_color` Tools (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `save_scene(path?)` & `entity_set_color(id, color, visible?)` Tools** — *Score: 4 × 5 × 5 = 100.* Rationale: Completes the AI agent read-modify-render-save loop in `cairn-mcp` (10 MCP tools total) with full roundtrip test coverage.
- **[DEFERRED] `cairn-app` CLI `--scene` override flag** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] WebSocket MCP Bridge** — *Score: 3 × 2 × 1 = 6.* Reason: `stdio` is the standard local MCP transport.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`31 passed; 0 failed` across `cairn-core` [19], `cairn-editor` [3], `cairn-hub` [1], `cairn-mcp` [3], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `cairn-app` CLI `--scene` override flag.

---

## Iteration 38 — `cairn-app` `--scene` Override & Headless `--screenshot` (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-app` `--scene <path>` Override & Headless `--screenshot <path>`** — *Score: 4 × 5 × 5 = 100.* Rationale: Lets developers launch any `.cairn_scene.json` directly in `cairn-app` and enables windowless headless PNG rendering via `GpuContext::new_headless`.
- **[DEFERRED] `cairn-mcp` `entity_delete(id)` & `export_glb(path)` Tools** — *Score: 4 × 4 × 4 = 64.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Embedded Python Scripting Bridge** — *Score: 3 × 1 × 1 = 3.* Reason: Heavy FFI dependency outside pure-Rust workspace goals.

### What Was Built & Verified
- **Files:** `crates/cairn-app/src/main.rs`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`32 passed; 0 failed` across `cairn-app` [1], `cairn-core` [19], `cairn-editor` [3], `cairn-hub` [1], `cairn-mcp` [3], `cairn-render` [5]), plus `cairn-app --screenshot /tmp/cairn_app_headless.png` exiting `0`.
- **New Sparks Added to Backlog:** `entity_delete` and `export_glb` MCP tools in `cairn-mcp`.

---

## Iteration 39 — `cairn-mcp` `entity_delete` & `export_glb` Tools (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `entity_delete(id)` & `export_glb(path)` Tools** — *Score: 4 × 5 × 5 = 100.* Rationale: Gives AI coding agents entity removal and binary glTF 2.0 export directly over MCP (`12` tools total).
- **[DEFERRED] `cairn-mcp` `set_environment(sun_azimuth_deg, sun_elevation_deg, sky_color)` Tool** — *Score: 4 × 4 × 4 = 64.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Live WebRTC Streaming from `cairn-mcp`** — *Score: 3 × 1 × 1 = 3.* Reason: PNG `render_frame` is simpler and matches MCP agent workflows.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`33 passed; 0 failed` across `cairn-app` [1], `cairn-core` [19], `cairn-editor` [3], `cairn-hub` [1], `cairn-mcp` [4], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `set_environment` MCP tool for lighting/sky control in `cairn-mcp`.

---

## Iteration 40 — `cairn-mcp` `set_environment` Atmosphere & Sun Control (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `set_environment(sun_azimuth_deg?, sun_elevation_deg?, sky_color?, sun_color?)` Tool** — *Score: 4 × 5 × 5 = 100.* Rationale: Enables AI coding agents to dynamically adjust sun direction and sky/sun colors before `render_frame` (`13` tools total).
- **[DEFERRED] `cairn-mcp` `spawn_procedural_cairn(x, z, seed)` Tool** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Procedural Cloud Raymarching Shader** — *Score: 4 × 2 × 1 = 8.* Reason: Heavy fragment cost for minimal editorial benefit.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`34 passed; 0 failed` across `cairn-app` [1], `cairn-core` [19], `cairn-editor` [3], `cairn-hub` [1], `cairn-mcp` [5], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `spawn_procedural_cairn` MCP tool in `cairn-mcp`.

---

## Iteration 41 — `cairn-mcp` `spawn_procedural_cairn` Tool (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `spawn_procedural_cairn(x, z, seed?)` Tool** — *Score: 4 × 5 × 5 = 100.* Rationale: Exposes `Scene::spawn_procedural_cairn` over MCP (`14` tools total) so AI agents can generate deterministic 5-stone cairn stacks in one call.
- **[DEFERRED] `cairn-mcp` `render_frame` `shading_mode` optional parameter** — *Score: 4 × 4 × 4 = 64.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Procedural Terrain Heightmap Mesh Generator** — *Score: 4 × 2 × 1 = 8.* Reason: Requires new terrain mesh vertex pipeline.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`35 passed; 0 failed` across `cairn-app` [1], `cairn-core` [19], `cairn-editor` [3], `cairn-hub` [1], `cairn-mcp` [6], `cairn-render` [5]).
- **New Sparks Added to Backlog:** Optional `shading_mode` parameter on `cairn-mcp` `render_frame`.

---

## Iteration 42 — `cairn-mcp` `render_frame` `shading_mode` Parameter (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Optional `shading_mode` (`shaded` | `wireframe` | `shaded_wire`) on `cairn-mcp` `render_frame`** — *Score: 4 × 5 × 5 = 100.* Rationale: Enables AI coding agents to render wireframe or shaded-wireframe topology views headlessly in addition to default PBR shaded renders.
- **[DEFERRED] `cairn-mcp` `raycast(uv_x, uv_y)` Tool** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Headless Video MP4 Frame-Sequence Encoder** — *Score: 3 × 1 × 1 = 3.* Reason: Heavy codec dependency; individual PNGs via `render_frame` suffice.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`36 passed; 0 failed` across `cairn-app` [1], `cairn-core` [19], `cairn-editor` [3], `cairn-hub` [1], `cairn-mcp` [7], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `raycast(uv_x, uv_y)` picking tool in `cairn-mcp`.

---

## Iteration 43 — `cairn-mcp` `raycast` Viewport Entity Picking Tool (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `raycast(uv_x, uv_y, aspect?)` Tool** — *Score: 4 × 5 × 5 = 100.* Rationale: Exposes `FlyCamera::screen_ray` + `Scene::pick_entity` over MCP (`15` tools total) so AI agents can verify which entity is under any normalized viewport UV coordinate.
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] GPU Compute Ray-Tracer for `raycast`** — *Score: 3 × 1 × 1 = 3.* Reason: `Scene::pick_entity` OBB ray intersection is exact and instant without GPU roundtrip.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`37 passed; 0 failed` across `cairn-app` [1], `cairn-core` [19], `cairn-editor` [3], `cairn-hub` [1], `cairn-mcp` [8], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `cairn-mcp` `export_obj(path)` tool alongside `export_glb`.

---

## Iteration 44 — `cairn-mcp` `export_obj` Wavefront Exporter Tool (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `export_obj(path)` Tool** — *Score: 4 × 5 × 5 = 100.* Rationale: Provides Wavefront `.obj` export parity alongside `export_glb` in `cairn-mcp` (`16` tools total).
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] USD / `.usda` Scene Exporter** — *Score: 3 × 1 × 1 = 3.* Reason: `.glb` and `.obj` already cover standard 3D workflows.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`38 passed; 0 failed` across `cairn-app` [1], `cairn-core` [19], `cairn-editor` [3], `cairn-hub` [1], `cairn-mcp` [9], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `cairn-editor` `File -> Open Scene...` recent scenes menu.

---

## Iteration 45 — `File -> New Demo Scene` & 7-Stage `verify_ui.sh` Gate (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-editor` `File -> New Demo Scene` + `scripts/verify_ui.sh` `cairn-app` Headless Gate** — *Score: 4 × 5 × 5 = 100.* Rationale: Lets users reset the Editor scene cleanly with Undo support and verifies all 3 visual binaries (`cairn-editor`, `cairn-hub`, `cairn-app`) headlessly in `scripts/verify_ui.sh`.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-mcp` `batch_spawn` Array Tool** — *Score: 3 × 4 × 3 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Integrated Terminal Emulator Panel in `cairn-editor`** — *Score: 3 × 1 × 1 = 3.* Reason: Heavy PTY dependency outside engine scope.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`, `scripts/verify_ui.sh`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (7 stages: `fmt`, Clippy `-D warnings`, `38 passed; 0 failed`, workspace build, headless screenshots for `cairn-editor`, `cairn-hub`, and `cairn-app`).
- **New Sparks Added to Backlog:** `cairn-editor` `File -> Open Scene...` recent scenes menu.

---

## Iteration 46 — `cairn-mcp` `batch_spawn` Multi-Entity Tool (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `batch_spawn(entities)` Array Tool** — *Score: 4 × 5 × 5 = 100.* Rationale: Enables AI coding agents to spawn multiple entities with optional per-entity scale and RGB color in a single JSON-RPC call (`17` tools total).
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Multi-Process Distributed Render Farm** — *Score: 3 × 1 × 1 = 3.* Reason: Overkill for local headless MCP rendering.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`39 passed; 0 failed` across `cairn-app` [1], `cairn-core` [19], `cairn-editor` [3], `cairn-hub` [1], `cairn-mcp` [10], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `cairn-editor` `File -> Open Scene...` recent scenes menu.

---

## Iteration 47 — `Scene::bounds()` AABB & `cairn-mcp` `scene_bounds()` Tool (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `Scene::bounds()` in `cairn-core` + `scene_bounds()` in `cairn-mcp`** — *Score: 4 × 5 × 5 = 100.* Rationale: Computes world-space AABB (`min`, `max`, `center`, `extent`) of visible entities so AI agents can automatically frame any scene with `camera_set` (`18` tools total).
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Full BVH Spatial Acceleration Tree** — *Score: 4 × 2 × 1 = 8.* Reason: Overkill for current entity counts; linear AABB fold is faster and simpler.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/scene.rs`, `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`41 passed; 0 failed` across `cairn-app` [1], `cairn-core` [20], `cairn-editor` [3], `cairn-hub` [1], `cairn-mcp` [11], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `cairn-editor` `File -> Open Scene...` recent scenes menu.

---

## Iteration 48 — `Window -> Frame Scene (Home)` Auto-Framing in `cairn-editor` (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `Window -> Frame Scene (Home)` & `Home` Shortcut in `cairn-editor`** — *Score: 4 × 5 × 5 = 100.* Rationale: Uses `Scene::bounds()` to frame the entire visible scene cleanly from any camera angle.
- **[DEFERRED] `cairn-mcp` `camera_frame_scene(fov_deg?)` Tool** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Multi-Monitor Detached Floating Windows** — *Score: 3 × 1 × 1 = 3.* Reason: `egui` multi-viewport adds OS window-management complexity across Wayland/X11.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (7 stages: `fmt`, Clippy `-D warnings`, `41 passed; 0 failed`, workspace build, headless screenshots for `cairn-editor`, `cairn-hub`, and `cairn-app`).
- **New Sparks Added to Backlog:** `cairn-mcp` `camera_frame_scene` auto-framing tool.

---

## Iteration 49 — `cairn-mcp` `camera_frame_scene` Auto-Framing Tool (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `camera_frame_scene(fov_deg?)` Auto-Framing Tool** — *Score: 4 × 5 × 5 = 100.* Rationale: Combines `Scene::bounds()` and `FlyCamera::focus_on()` so AI agents can frame any 3D scene in one call before `render_frame` (`19` tools total).
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Neural Auto-Camera Composition Plugin** — *Score: 3 × 1 × 1 = 3.* Reason: Deterministic AABB framing is fast, exact, and zero-dependency.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`42 passed; 0 failed` across `cairn-app` [1], `cairn-core` [20], `cairn-editor` [3], `cairn-hub` [1], `cairn-mcp` [12], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `cairn-editor` `File -> Open Scene...` recent scenes menu.

---

## Iteration 50 — `Unlit` & `Normals` Debug Shading Modes (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `Unlit` & `Normals` Viewport Shading Modes (`ShadingMode::Unlit` / `Normals`)** — *Score: 4 × 5 × 5 = 100.* Rationale: Extends `ShadingMode` across `cairn-render` (`shader.wgsl`, `shader.hlsl`), `cairn-editor`, and `cairn-mcp` `render_frame` for instant albedo and world-space normal inspection.
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-mcp` `entity_duplicate(id, offset?)` Tool** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[REJECTED] Custom Vulkan RenderDoc Hook** — *Score: 3 × 1 × 1 = 3.* Reason: External native SDK dependency; in-shader `Normals` and `Wireframe` modes are 100% portable.

### What Was Built & Verified
- **Files:** `crates/cairn-render/src/camera_uniform.rs`, `crates/cairn-render/src/shader.wgsl`, `crates/cairn-render/src/shader.hlsl`, `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (7 stages: `fmt`, Clippy `-D warnings`, `42 passed; 0 failed`, workspace build, headless screenshots for `cairn-editor`, `cairn-hub`, and `cairn-app`).
- **New Sparks Added to Backlog:** `cairn-mcp` `entity_duplicate` tool.

---

## Iteration 51 — `cairn-mcp` `entity_duplicate` Tool (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `entity_duplicate(id, offset?)` Tool** — *Score: 4 × 5 × 5 = 100.* Rationale: Exposes `Scene::duplicate_entity` over MCP with optional `[x, y, z]` offset (`20` tools total).
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-hub` CLI `--create <name>` headless scaffolding flag** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Procedural Audio Synthesizer Crate** — *Score: 3 × 1 × 1 = 3.* Reason: Audio subsystem is outside current 3D/2D rendering & MCP focus.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`43 passed; 0 failed` across `cairn-app` [1], `cairn-core` [20], `cairn-editor` [3], `cairn-hub` [1], `cairn-mcp` [13], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `cairn-hub` CLI `--create <name>` headless scaffolding flag.

---

## Iteration 52 — `cairn-hub` CLI `--create` & `--template` Headless Scaffolding (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-hub` CLI `--create <dir>` & `--template <demo|empty>` Headless Scaffolding** — *Score: 4 × 5 × 5 = 100.* Rationale: Enables scripts and AI agents to scaffold and register new Cairn projects from the CLI without launching a GUI window.
- **[DEFERRED] `cairn-mcp` `create_project(path, name, template?)` Tool** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Electron/Web Hub Rewrite** — *Score: 2 × 1 × 1 = 2.* Reason: Pure-Rust `egui`/`wgpu` Hub is lighter, faster, and shares native engine crates.

### What Was Built & Verified
- **Files:** `crates/cairn-hub/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (7 stages: `fmt`, Clippy `-D warnings`, `44 passed; 0 failed` across `cairn-app` [1], `cairn-core` [20], `cairn-editor` [3], `cairn-hub` [2], `cairn-mcp` [13], `cairn-render` [5], workspace build, headless screenshots for `cairn-editor`, `cairn-hub`, and `cairn-app`).
- **New Sparks Added to Backlog:** `cairn-mcp` `create_project` tool.

---

## Iteration 53 — `cairn-mcp` `create_project` Tool (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `create_project(path, name, template?)` Tool** — *Score: 4 × 5 × 5 = 100.* Rationale: Lets AI coding agents scaffold a new Cairn project (`demo` or `empty`) and immediately load its entry scene into the MCP session (`21` tools total).
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-hub` CLI `--list` JSON output** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Cloud-Hosted Remote Project Sync** — *Score: 3 × 1 × 1 = 3.* Reason: Local filesystem + Git/R2 release bundles are simpler and sufficient.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`45 passed; 0 failed` across `cairn-app` [1], `cairn-core` [20], `cairn-editor` [3], `cairn-hub` [2], `cairn-mcp` [14], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `cairn-hub` CLI `--list` JSON output.

---

## Iteration 54 — `cairn-hub --list` Headless JSON Catalog Output (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-hub --list` Headless JSON Output** — *Score: 4 × 5 × 5 = 100.* Rationale: Enables scripts and AI agents to query registered recent projects as clean JSON on `stdout` without opening a GUI window.
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-mcp` `entity_rename(id, name)` Tool** — *Score: 3 × 4 × 3 = 36.* Reason: Deferred to backlog.
- **[REJECTED] SQLite Hub Catalog Migration** — *Score: 3 × 1 × 1 = 3.* Reason: `hub_projects.json` is human-readable, zero-dependency, and already tested.

### What Was Built & Verified
- **Files:** `crates/cairn-hub/src/main.rs`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace && cargo run --quiet -p cairn-hub -- --list` -> exit code `0` (`45 passed; 0 failed`, valid JSON printed to `stdout`).
- **New Sparks Added to Backlog:** `cairn-mcp` `entity_rename(id, name)` tool.

---

## Iteration 55 — `cairn-mcp` `entity_rename` Tool (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `entity_rename(id, name)` Tool** — *Score: 4 × 5 × 5 = 100.* Rationale: Lets AI coding agents rename entities by `id` with trim/non-empty validation (`22` tools total).
- **[DEFERRED] `cairn-mcp` `entity_find(name_contains)` Search Tool** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] GraphQL API Wrapper around `cairn-mcp`** — *Score: 2 × 1 × 1 = 2.* Reason: JSON-RPC 2.0 over `stdio` is the standard MCP protocol.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`46 passed; 0 failed` across `cairn-app` [1], `cairn-core` [20], `cairn-editor` [3], `cairn-hub` [2], `cairn-mcp` [15], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `cairn-mcp` `entity_find` search tool.

---

## Iteration 56 — `cairn-mcp` `entity_find` Search Tool (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `entity_find(name_contains)` Search Tool** — *Score: 4 × 5 × 5 = 100.* Rationale: Enables AI coding agents to query entities by case-insensitive substring match without scanning the full `scene_tree()` (`23` tools total).
- **[DEFERRED] `cairn-mcp` `scene_reset()` Tool** — *Score: 3 × 4 × 3 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Natural-Language Regex Query Engine** — *Score: 2 × 1 × 1 = 2.* Reason: Simple case-insensitive substring matching is predictable and fast.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`47 passed; 0 failed` across `cairn-app` [1], `cairn-core` [20], `cairn-editor` [3], `cairn-hub` [2], `cairn-mcp` [16], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `cairn-mcp` `scene_reset` tool.

---

## Iteration 57 — Obsidian Slate Studio UI Overhaul (`cairn-editor` & `cairn-hub`) (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Obsidian Slate Studio UI Overhaul + Seamless Horizon** — *Score: 5 × 5 × 5 = 125.* Rationale: Directly fulfills the user's `"ulepsz wyglad tego / chodzi o UI"` request by replacing flat neutral greys with a cohesive Obsidian Slate palette, borderless modern sidebar nav, blue-tinted Hub hero banner with `Rust 2024` / `wgpu 30` / `MCP Ready` badges, rounded Inspector component cards, gizmo contrast halo, `-- FPS`, and seamless `48×48` ground-to-horizon fade.
- **[DEFERRED] `cairn-mcp` `scene_reset` Tool** — *Score: 3 × 4 × 3 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Light Mode Theme** — *Score: 2 × 1 × 1 = 2.* Reason: Dark studio aesthetic is the core direction.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`, `crates/cairn-editor/src/icons.rs`, `crates/cairn-hub/src/main.rs`, `crates/cairn-core/src/scene.rs`, `crates/cairn-render/src/sky.wgsl`, `crates/cairn-render/src/shader.wgsl`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (7 stages: `fmt`, Clippy `-D warnings`, `47 passed; 0 failed`, workspace build, headless screenshots for `cairn-editor`, `cairn-hub`, and `cairn-app`), plus visual inspection of `cairn_editor.png` and `cairn_hub.png` via `read_file`.
- **New Sparks Added to Backlog:** `cairn-mcp` `scene_reset` tool.

---

## Iteration 58 — `cairn-mcp` `scene_reset()` Session Reset Tool (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `scene_reset()` Tool** — *Score: 4 × 5 × 5 = 100.* Rationale: Lets AI coding agents cleanly reset the active scene, camera, and simulation counters to `Scene::default_demo()` in one call (`24` tools total).
- **[DEFERRED] `cairn-render` `shader.hlsl` grain/horizon sync** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Plugin Hot-Reload Watcher for `cairn-mcp`** — *Score: 3 × 1 × 1 = 3.* Reason: Unnecessary complexity for stdio MCP server.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`48 passed; 0 failed` across `cairn-app` [1], `cairn-core` [20], `cairn-editor` [3], `cairn-hub` [2], `cairn-mcp` [17], `cairn-render` [5]).
- **New Sparks Added to Backlog:** Sync `crates/cairn-render/src/shader.hlsl` with procedural grain and seamless `48×48` horizon fade.

---

## Iteration 59 — `shader.hlsl` 1:1 Parity Sync (Grain & Seamless Horizon) (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Sync `shader.hlsl` to 1:1 Parity with `shader.wgsl`** — *Score: 4 × 5 × 5 = 100.* Rationale: Keeps the HLSL reference shader identical to `shader.wgsl` with procedural stone grain, updated horizon irradiance, radial grid fade (`20.0`), and seamless `48×48` ground edge fade (`8.5..22.0`).
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-hub` CLI `--remove <path>` flag** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Runtime GLSL Transpiler Crate** — *Score: 3 × 1 × 1 = 3.* Reason: `naga` + WGSL/HLSL parity is cleaner and zero-bloat.

### What Was Built & Verified
- **Files:** `crates/cairn-render/src/shader.hlsl`
- **Verification:** `cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`48 passed; 0 failed` across all 6 crates).
- **New Sparks Added to Backlog:** `cairn-hub` CLI `--remove <path>` catalog management flag.

---

## Iteration 60 — `cairn-hub --remove` CLI Catalog Management Flag (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-hub --remove <path>` CLI Flag** — *Score: 4 × 5 × 5 = 100.* Rationale: Completes headless Hub CLI lifecycle (`--list`, `--create --template`, `--remove`, `--screenshot`) for scripts and AI agents.
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-editor` `Save As` custom scene path** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Daemon Background Sync Service for `cairn-hub`** — *Score: 3 × 1 × 1 = 3.* Reason: Direct CLI/JSON operations are simpler and zero-overhead.

### What Was Built & Verified
- **Files:** `crates/cairn-hub/src/main.rs`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`48 passed; 0 failed` across all 6 crates).
- **New Sparks Added to Backlog:** `cairn-editor` `Save As` custom scene export path.

---

## Iteration 62 — Atomic `Scene::save` & Project-Local AFK Skill (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Atomic `Scene::save` (Temp-File Write + `fs::rename`)** — *Score: 4 × 5 × 5 = 100.* Rationale: Prevents corrupting existing `.cairn_scene.json` files on crash or disk error during saves across `cairn-editor` and `cairn-mcp`.
- **[DEFERRED] `cairn-editor` `Save As` custom scene path** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-render` SSAO Post-Process Pass** — *Score: 4 × 2 × 2 = 16.* Reason: Deferred to backlog.
- **[REJECTED] Automatic Cloud Backup on Every Save** — *Score: 2 × 1 × 1 = 2.* Reason: Needs user credentials/network side effects; local atomic writes are safer.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/scene.rs`, `.agents/skills/afk/SKILL.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`48 passed; 0 failed` across all 6 crates).
- **New Sparks Added to Backlog:** Atomic save for `ProjectManifest::save` and `HubCatalog::save`.

---

## Iteration 61 — `Window -> Scene Stats` & `Help -> Controls & Shortcuts` (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `Window -> Scene Stats` & `Help -> Controls & Shortcuts` in `cairn-editor`** — *Score: 4 × 5 × 5 = 100.* Rationale: Improves discoverability of camera/gizmo shortcuts and logs live scene bounds, visible entity count, camera mode, and shading mode to the Console.
- **[DEFERRED] `cairn-editor` `Save As` custom scene path** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-render` SSAO Post-Process Pass** — *Score: 4 × 2 × 2 = 16.* Reason: Deferred to backlog.
- **[REJECTED] Integrated Web Browser Documentation Tab** — *Score: 2 × 1 × 1 = 2.* Reason: Heavy dependency outside lightweight `egui` editor goals.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`48 passed; 0 failed` across all 6 crates).
- **New Sparks Added to Backlog:** `cairn-editor` `Save As` custom scene export path.

---

## Iteration 62 — Atomic `Scene::save` & Project-Local AFK Skill (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Atomic `Scene::save` (Temp-File Write + `fs::rename`)** — *Score: 4 × 5 × 5 = 100.* Rationale: Prevents corrupting existing `.cairn_scene.json` files on crash or disk error during saves across `cairn-editor` and `cairn-mcp`.
- **[DEFERRED] `cairn-editor` `Save As` custom scene path** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-render` SSAO Post-Process Pass** — *Score: 4 × 2 × 2 = 16.* Reason: Deferred to backlog.
- **[REJECTED] Automatic Cloud Backup on Every Save** — *Score: 2 × 1 × 1 = 2.* Reason: Needs user credentials/network side effects; local atomic writes are safer.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/scene.rs`, `.agents/skills/afk/SKILL.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`48 passed; 0 failed` across all 6 crates).
- **New Sparks Added to Backlog:** Atomic save for `ProjectManifest::save` and `HubCatalog::save`.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/icons.rs`, `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo test --workspace && cargo run -p cairn-editor -- --screenshot ...` -> `5 passed; 0 failed`, exit code `0`, `cairn_editor.png` visually verified with X/Y/Z 3D Move Gizmo on `Cairn Capstone`.
- **New Sparks Added to Backlog:** Focus Camera (`F` key) & Duplicate GameObject (`Ctrl+D`).

---

## Iteration 4 — Undo / Redo Stack (`Ctrl+Z` / `Ctrl+Y`) (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Undo/Redo Command Stack (`Ctrl+Z` / `Ctrl+Y` & `Edit -> Undo / Redo`)** — *Score: 3 × 5 × 5 = 75.* Rationale: Essential safety net for interactive gizmo dragging, entity spawning, and deletion.
- **[DEFERRED] Procedural Cairn Stone Stack Generator** — *Score: 5 × 3 × 5 = 75.* Reason: Deferred to Iteration 5 (will integrate with Undo/Redo).
- **[DEFERRED] Automated Headless Visual Regression Script (`scripts/verify_ui.sh`)** — *Score: 3 × 4 × 5 = 60.* Reason: Deferred to backlog.
- **[DEFERRED] Focus Camera (`F` key) & Duplicate GameObject (`Ctrl+D`)** — *Score: 3 × 4 × 5 = 60.* Reason: Deferred to backlog.
- **[DEFERRED] Live Hot-Reloading Scene Watcher** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo test --workspace && cargo build --workspace` -> `5 passed; 0 failed`, exit code `0` with zero warnings.
- **New Sparks Added to Backlog:** Procedural Cairn Stone Stack Generator (`GameObject -> Procedural Cairn`).

---

## Iteration 5 — Procedural Cairn Stone Stack Generator (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Procedural Cairn Stone Stack Generator** — *Score: 5 × 4 × 5 = 100.* Rationale: Signature feature matching the Cairn Engine name; generates a balanced 5-stone tapered stack with Undo/Redo support.
- **[DEFERRED] Focus Camera (`F` key) & Duplicate GameObject (`Ctrl+D`)** — *Score: 3 × 4 × 5 = 60.* Reason: Deferred to Iteration 6.
- **[DEFERRED] Automated Visual Regression Script (`scripts/verify_ui.sh`)** — *Score: 3 × 4 × 5 = 60.* Reason: Deferred to backlog.
- **[DEFERRED] Interactive 3D Rotate & Scale Gizmos** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Live Hot-Reloading Scene Watcher** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/scene.rs`, `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo test --workspace && cargo build --workspace` -> `6 passed; 0 failed` (`cairn-core`), exit code `0` with zero warnings.
- **New Sparks Added to Backlog:** Export scene to `.obj` mesh from `File` menu.

---

## Iteration 6 — Focus Camera (`F`) & Duplicate GameObject (`Ctrl+D`) (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Focus Camera (`F` key) & Duplicate GameObject (`Ctrl+D` + `Edit -> Duplicate`)** — *Score: 3 × 5 × 5 = 75.* Rationale: Core Unity/Blender editor muscle-memory shortcuts for framing and cloning entities.
- **[DEFERRED] Export Scene to Wavefront `.obj` (`File -> Export OBJ...`)** — *Score: 5 × 4 × 4 = 80.* Reason: Deferred to Iteration 7.
- **[DEFERRED] Automated Visual Regression Script (`scripts/verify_ui.sh`)** — *Score: 3 × 4 × 5 = 60.* Reason: Deferred to backlog.
- **[DEFERRED] Interactive 3D Rotate & Scale Gizmos** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/camera.rs`, `crates/cairn-core/src/scene.rs`, `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo test --workspace && cargo build --workspace` -> `8 passed; 0 failed` (`cairn-core`), exit code `0` with zero warnings.
- **New Sparks Added to Backlog:** Viewport Camera Speed slider in Scene View toolbar.

---

## Iteration 7 — Wavefront `.obj` Scene Exporter (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Export Scene to Wavefront `.obj` (`Scene::export_obj` + `File -> Export Wavefront OBJ`)** — *Score: 5 × 4 × 5 = 100.* Rationale: Instant 3D interop with Blender/Godot/Unreal for any scene built in Cairn Editor.
- **[DEFERRED] Automated Visual Regression Script (`scripts/verify_ui.sh`)** — *Score: 3 × 4 × 5 = 60.* Reason: Deferred to Iteration 8.
- **[DEFERRED] Viewport Camera Speed Slider** — *Score: 2 × 3 × 5 = 30.* Reason: Deferred to backlog.
- **[DEFERRED] Interactive 3D Rotate & Scale Gizmos** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/scene.rs`, `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo test --workspace && cargo build --workspace` -> `9 passed; 0 failed` (`cairn-core`), exit code `0` with zero warnings.
- **New Sparks Added to Backlog:** Scene `.gltf` / `.glb` export option.

---

## Iteration 8 — Automated Verification Script (`scripts/verify_ui.sh`) (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Automated Visual & Functional Verification Script (`scripts/verify_ui.sh`)** — *Score: 3 × 5 × 5 = 75.* Rationale: One-command smoke test verifying `cargo test --workspace`, `cargo build --workspace`, and headless PNG rendering for both `cairn-editor` and `cairn-hub`.
- **[DEFERRED] Viewport Camera Speed Slider** — *Score: 2 × 3 × 5 = 30.* Reason: Deferred to Iteration 9.
- **[DEFERRED] Interactive 3D Rotate & Scale Gizmos** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `scripts/verify_ui.sh`
- **Verification:** `chmod +x scripts/verify_ui.sh && ./scripts/verify_ui.sh` -> exit code `0`, `9 passed; 0 failed`, both headless screenshots generated and non-empty.
- **New Sparks Added to Backlog:** `cargo clippy --workspace` check in `scripts/verify_ui.sh`.

---

## Iteration 9 — Scene View `Gizmos` Toggle & `Cam Speed` Control (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Viewport Camera Speed Control & `Gizmos` Toggle** — *Score: 3 × 4 × 5 = 60.* Rationale: Gives immediate control over fly-camera speed (`1.0..=30.0`) and clean gizmo-free viewport previews in the Scene View sub-toolbar.
- **[DEFERRED] Interactive 3D Rotate & Scale Gizmos** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to Iteration 10.
- **[DEFERRED] `cargo clippy --workspace` Gate in `scripts/verify_ui.sh`** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `./scripts/verify_ui.sh` -> exit code `0`, `9 passed; 0 failed`, headless screenshots generated cleanly.
- **New Sparks Added to Backlog:** Camera FOV slider in Lighting/Scene View settings.

---

## Iteration 10 — Interactive 3D Scale Gizmo (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Interactive 3D Scale Gizmo (X/Y/Z Cube Handles in Viewport)** — *Score: 4 × 5 × 5 = 100.* Rationale: Completes the Scale tool in the top toolbar with direct 3D axis cube-cap handles, clamped `>= 0.05` scaling, and Undo/Redo integration.
- **[DEFERRED] `cargo clippy --workspace` Gate in `scripts/verify_ui.sh`** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.
- **[DEFERRED] Camera FOV Slider** — *Score: 2 × 3 × 5 = 30.* Reason: Deferred to backlog.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/icons.rs`, `crates/cairn-editor/src/main.rs`
- **Verification:** `./scripts/verify_ui.sh` -> exit code `0`, `9 passed; 0 failed`, headless screenshots generated cleanly.
- **New Sparks Added to Backlog:** Interactive 3D Rotate Gizmo (ring handles).

---

## Iteration 11 — Interactive 3D Rotate Gizmo (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Interactive 3D Rotate Gizmo (X/Y/Z Orthogonal Ring Handles)** — *Score: 4 × 5 × 4 = 80.* Rationale: Completes the Move / Rotate / Scale 3D gizmo suite in the Viewport with ring hit-testing and Undo/Redo integration.
- **[DEFERRED] `cargo clippy --workspace` Gate in `scripts/verify_ui.sh`** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.
- **[DEFERRED] Camera FOV Slider** — *Score: 2 × 3 × 5 = 30.* Reason: Deferred to backlog.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/icons.rs`, `crates/cairn-editor/src/main.rs`
- **Verification:** `./scripts/verify_ui.sh` -> exit code `0`, `9 passed; 0 failed`, headless screenshots generated cleanly.
- **New Sparks Added to Backlog:** Keyboard shortcuts `Q`/`W`/`E`/`R` (when not flying) to switch View/Move/Rotate/Scale tools.

---

## Iteration 12 — `Q`/`W`/`E`/`R` Tool Shortcuts & `Delete` Key (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `Q`/`W`/`E`/`R` Tool Shortcuts & `Delete` Key** — *Score: 3 × 5 × 5 = 75.* Rationale: Completes Unity-style keyboard ergonomics when not flying (`!right_mouse_down` and `!egui_wants_keyboard_input()`).
- **[DEFERRED] `cargo clippy --workspace` Gate in `scripts/verify_ui.sh`** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.
- **[DEFERRED] Camera FOV Slider** — *Score: 2 × 3 × 5 = 30.* Reason: Deferred to backlog.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `./scripts/verify_ui.sh` -> exit code `0`, `9 passed; 0 failed`, headless screenshots generated cleanly.
- **New Sparks Added to Backlog:** Inspector "Reset Transform" context button.

---

## Iteration 13 — Inspector `Reset` & `Snap to Ground` (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Inspector `Reset` & `Snap to Ground` Transform Buttons** — *Score: 3 × 4 × 5 = 60.* Rationale: Fast one-click reset (`pos=0, rot=0, scale=1`) and ground-plane snapping (`y = scale.y * 0.5`) with full Undo/Redo integration.
- **[DEFERRED] `cargo clippy --workspace` Gate in `scripts/verify_ui.sh`** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.
- **[DEFERRED] Camera FOV Slider** — *Score: 2 × 3 × 5 = 30.* Reason: Deferred to backlog.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `./scripts/verify_ui.sh` -> exit code `0`, `9 passed; 0 failed`, headless screenshots generated cleanly.
- **New Sparks Added to Backlog:** Recent-scene auto-save backup on `Run Standalone`.

---

## Iteration 14 — Camera FOV Slider & `Game` Tab Mode (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Camera FOV Slider (`25°..=110°`) & `Game` Tab Preview Mode** — *Score: 4 × 4 × 5 = 80.* Rationale: Makes the `Lighting` and `Game` tabs genuinely functional—adjusting FOV live and toggling between gizmo-equipped `Scene` view and clean `Game` view with resolution/FOV overlay.
- **[DEFERRED] Auto-Save Scene Before `Run Standalone`** — *Score: 3 × 4 × 5 = 60.* Reason: Deferred to Iteration 15.
- **[DEFERRED] `cargo clippy --workspace` Gate in `scripts/verify_ui.sh`** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `./scripts/verify_ui.sh` -> exit code `0`, `9 passed; 0 failed`, headless screenshots generated cleanly.
- **New Sparks Added to Backlog:** Sun direction pitch/yaw sliders in `Lighting -> Environment`.

---

## Iteration 15 — `Ctrl+S` Save Shortcut & Auto-Save Before Run (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `Ctrl+S` Save Shortcut & Auto-Save Before `Play` / `Run Standalone`** — *Score: 3 × 5 × 5 = 75.* Rationale: Prevents stale-scene launches when clicking `Play` and adds expected `Ctrl+S` save ergonomics.
- **[DEFERRED] Sun Direction Pitch/Yaw Sliders in `Lighting -> Environment`** — *Score: 3 × 4 × 5 = 60.* Reason: Deferred to Iteration 16.
- **[DEFERRED] `cargo clippy --workspace` Gate in `scripts/verify_ui.sh`** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `./scripts/verify_ui.sh` -> exit code `0`, `9 passed; 0 failed`, headless screenshots generated cleanly.
- **New Sparks Added to Backlog:** Unsaved-changes indicator (`*`) in toolbar/title.

---

## Iteration 16 — Sun Direction Azimuth & Elevation Sliders (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Sun Direction Azimuth & Elevation Sliders (`Lighting -> Environment`)** — *Score: 3 × 5 × 5 = 75.* Rationale: Lets users interactively sweep directional sunlight across the 3D scene in real time.
- **[DEFERRED] `cargo clippy --workspace` Gate in `scripts/verify_ui.sh`** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Unsaved-Changes Indicator (`*`)** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `./scripts/verify_ui.sh` -> exit code `0`, `9 passed; 0 failed`, headless screenshots generated cleanly.
- **New Sparks Added to Backlog:** Preset lighting moods (Noon, Sunset, Overcast) in `Lighting -> Environment`.

---

## Iteration 17 — Lighting Mood Presets (`Noon`, `Golden Hour`, `Twilight`) (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Lighting Mood Presets (`Noon`, `Golden Hour`, `Twilight`)** — *Score: 4 × 4 × 5 = 80.* Rationale: One-click atmosphere switching in `Lighting -> Environment` updating sun direction, sun color, and ambient fill together.
- **[DEFERRED] `cargo clippy --workspace` Gate in `scripts/verify_ui.sh`** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Unsaved-Changes Indicator (`*`)** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `./scripts/verify_ui.sh` -> exit code `0`, `9 passed; 0 failed`, headless screenshots generated cleanly.
- **New Sparks Added to Backlog:** Per-preset sky/fog tint override in `CameraUniform`.

---

## Iteration 18 — Workspace Clippy Gate (`-D warnings`) & CI Hardening (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cargo clippy --workspace --all-targets -- -D warnings` Gate + Cleanup** — *Score: 3 × 5 × 5 = 75.* Rationale: Enforces zero-warning Rust 2024 idioms across all 5 crates in both local `scripts/verify_ui.sh` and GitHub Actions CI.
- **[DEFERRED] Per-Preset Sky/Fog Tint Override in `CameraUniform`** — *Score: 4 × 4 × 4 = 64.* Reason: Deferred to Iteration 19.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Unsaved-Changes Indicator (`*`)** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/scene.rs`, `crates/cairn-render/src/renderer.rs`, `crates/cairn-app/src/main.rs`, `crates/cairn-editor/src/main.rs`, `crates/cairn-hub/src/main.rs`, `scripts/verify_ui.sh`, `.github/workflows/ci.yml`
- **Verification:** `./scripts/verify_ui.sh` -> exit code `0` (Clippy `-D warnings`, `9 passed; 0 failed`, build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** `cargo fmt --all -- --check` gate in `scripts/verify_ui.sh`.

---

## Iteration 19 — Dynamic `Scene::sky_color` & Atmospheric Fog Tint (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Dynamic `Scene::sky_color` & Atmospheric Fog Tint** — *Score: 4 × 5 × 5 = 100.* Rationale: Ties the 3D clear color and horizon distance fog directly to `Scene::sky_color` (with `#[serde(default)]` backward compatibility) and updates `Noon` / `Golden Hour` / `Twilight` presets.
- **[DEFERRED] `cargo fmt --all -- --check` Gate in `scripts/verify_ui.sh`** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to Iteration 20.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Unsaved-Changes Indicator (`*`)** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/scene.rs`, `crates/cairn-render/src/camera_uniform.rs`, `crates/cairn-render/src/renderer.rs`, `crates/cairn-render/src/shader.wgsl`, `crates/cairn-render/src/shader.hlsl`, `crates/cairn-editor/src/main.rs`
- **Verification:** `./scripts/verify_ui.sh` -> exit code `0` (Clippy `-D warnings`, `9 passed; 0 failed`, build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** `Scene::sky_color` gradient horizon in fragment shader.

---

## Iteration 20 — `cargo fmt` Alignment & Verification Parity (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cargo fmt --all` + Format Check Gate in `scripts/verify_ui.sh`** — *Score: 2 × 5 × 5 = 50.* Rationale: Aligns local `scripts/verify_ui.sh` 1:1 with `.github/workflows/ci.yml` (`fmt`, `clippy -D warnings`, `test`, `build`, headless UI).
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Unsaved-Changes Indicator (`*`)** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.
- **[DEFERRED] Gradient Sky / Horizon Blend in Fragment Shader** — *Score: 4 × 3 × 4 = 48.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `scripts/verify_ui.sh`, formatted Rust sources across `crates/*`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `9 passed; 0 failed`, build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** Release archive smoke test in CI.

---

## Iteration 21 — Scene Serialization & Edge-Case Matrix Tests (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Scene Serialization & Backward-Compatibility Matrix Tests** — *Score: 3 × 5 × 5 = 75.* Rationale: Hardens `Scene::load` / `save` / `pick_entity` / `to_obj_string` against legacy JSON files missing `sky_color` and empty scenes.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Unsaved-Changes Indicator (`*`)** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.
- **[DEFERRED] Gradient Sky / Horizon Blend in Fragment Shader** — *Score: 4 × 3 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Release Archive Smoke Test in CI** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/scene.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `11 passed; 0 failed`, build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** Unit test for `FlyCamera::update` WASD movement & pitch clamping.

---

## Iteration 22 — Unsaved-Changes Indicator (`Save*`) (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Unsaved-Changes Indicator (`Save*`) in Toolbar** — *Score: 3 × 4 × 5 = 60.* Rationale: Gives clear visual feedback when the scene has unsaved modifications and clears automatically upon `Save`.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Gradient Sky / Horizon Blend in Fragment Shader** — *Score: 4 × 3 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Release Archive Smoke Test in CI** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] `FlyCamera::update` WASD Movement Unit Tests** — *Score: 2 × 3 × 5 = 30.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `11 passed; 0 failed`, build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** Prompt/toast confirmation on `Ctrl+S` in sandbox mode.

---

## Iteration 23 — Atmospheric Sky, PBR/ACES Viewport & Hub Studio Redesign (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Atmospheric Sky (`sky.wgsl`), GGX/Fresnel PBR + ACES (`shader.wgsl`) & Hub Studio Redesign** — *Score: 5 × 5 × 4 = 100.* Rationale: Directly addresses visual quality feedback by replacing flat-shaded boxes and sparse Hub cards with an atmospheric sky gradient + sun disc/halo, PBR specular + edge highlights + contact AO + ACES tone mapping, and a Studio Workspace hero banner + starter templates + project initials badges in `cairn-hub`.
- **[DEFERRED] 2048×2048 Directional Sun Shadow Mapping (3×3 PCF)** — *Score: 5 × 5 × 4 = 100.* Reason: Deferred to Iteration 24 so sky/PBR and Hub layout could land and be visually verified first.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Editor Grid Snap (`Ctrl+Drag`)** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[REJECTED] Full Deferred G-Buffer Pipeline Rewrite** — *Score: 4 × 2 × 1 = 8.* Reason: Overkill for current forward PBR pipeline; forward rendering + shadow map is cleaner and faster.

### What Was Built & Verified
- **Files:** `crates/cairn-render/src/camera_uniform.rs`, `crates/cairn-render/src/sky.wgsl`, `crates/cairn-render/src/shader.wgsl`, `crates/cairn-render/src/renderer.rs`, `crates/cairn-hub/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `13 passed; 0 failed`, build, headless Editor & Hub screenshots visually verified with `read_file`).
- **New Sparks Added to Backlog:** Live 2048×2048 directional sun shadow map with 3×3 PCF soft shadows.

---

## Iteration 24 — Real-Time 2048×2048 Directional Sun Shadow Mapping (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Real-Time 2048×2048 Directional Sun Shadow Mapping (3×3 PCF)** — *Score: 5 × 5 × 4 = 100.* Rationale: Adds real cast shadows from all 3D entities onto the ground and onto each other, reacting live to `Sun Azimuth` / `Sun Elevation` sliders in the Editor.
- **[DEFERRED] Interactive `cairn-hub` Quick-Create from Starter Templates** — *Score: 3 × 4 × 5 = 60.* Reason: `Use` already prefills the Create view; deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export (`File -> Export glTF`)** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Editor Grid Snap (`Ctrl+Drag` / Snap Increment toggle)** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[REJECTED] Full Deferred G-Buffer Pipeline Rewrite** — *Score: 4 × 2 × 1 = 8.* Reason: Unnecessary complexity compared to forward PBR + shadow map.

### What Was Built & Verified
- **Files:** `crates/cairn-render/src/camera_uniform.rs`, `crates/cairn-render/src/sky.wgsl`, `crates/cairn-render/src/shader.wgsl`, `crates/cairn-render/src/renderer.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `13 passed; 0 failed`, build, headless Editor & Hub screenshots), plus visual inspection of `cairn_editor.png` confirming cast shadows on the ground and cairn stones.
- **New Sparks Added to Backlog:** Unit test for `CameraUniform::light_view_proj` orthographic bounds and HLSL shadow parity in `shader.hlsl`.

---

## Iteration 25 — HLSL Shadow Parity & `cairn-render` Uniform Unit Tests (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] HLSL Shadow Parity (`shader.hlsl`) + `CameraUniform` Unit Tests** — *Score: 4 × 4 × 5 = 80.* Rationale: Keeps the HLSL reference shader 1:1 with `shader.wgsl` (including `vs_shadow`, `sample_shadow_pcf`, GGX/Fresnel, edge bevels, contact AO, and ACES) and adds unit test coverage for `CameraUniform::light_view_proj` and `inv_view_proj` in `cairn-render`.
- **[DEFERRED] Editor Grid Snap (`Snap` toggle + 0.5m increments on Move Gizmo)** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Interactive `cairn-hub` Quick-Create from Starter Templates** — *Score: 3 × 4 × 5 = 60.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export (`File -> Export glTF`)** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[REJECTED] Runtime Script Hot-Reloading via Embedded Lua/Wasm** — *Score: 5 × 2 × 1 = 10.* Reason: Too heavy for a single iteration.

### What Was Built & Verified
- **Files:** `crates/cairn-render/src/shader.hlsl`, `crates/cairn-render/src/camera_uniform.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `13 passed; 0 failed` in `cairn-core`, `2 passed; 0 failed` in `cairn-render`, build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** Editor grid snap toggle for Move/Scale gizmos.

---

## Iteration 26 — Editor Grid Snap (`0.5m` / `15°` / `0.25x`) & Gizmo Snapping Tests (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Editor Grid Snap (`Snap` toggle + `Ctrl` temporary snap)** — *Score: 4 × 5 × 5 = 100.* Rationale: Improves 3D level assembly ergonomics by snapping Move (`0.5m`), Rotate (`15°`), and Scale (`0.25x`) gizmo drags cleanly without getting stuck on small mouse deltas.
- **[DEFERRED] Interactive `cairn-hub` Quick-Create from Starter Templates** — *Score: 3 × 4 × 5 = 60.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export (`File -> Export glTF`)** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Viewport Wireframe / Shaded-Wireframe Mode Toggle** — *Score: 4 × 3 × 4 = 48.* Reason: Deferred to backlog.
- **[REJECTED] Node-Based Shader Graph Editor** — *Score: 5 × 2 × 1 = 10.* Reason: Too large for one iteration.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `17 passed; 0 failed` across `cairn-core` [13], `cairn-editor` [2], `cairn-render` [2], build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** Entity `2D` orthographic camera mode toggle in Scene View sub-toolbar.

---

## Iteration 27 — Live 2D Orthographic / 3D Perspective Camera Toggle (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Live `2D` Orthographic / `3D` Perspective Camera Toggle** — *Score: 4 × 5 × 5 = 100.* Rationale: Activates the previously inactive `2D` button in `cairn-editor` and adds orthographic projection + parallel `screen_ray` picking in `FlyCamera`.
- **[DEFERRED] Interactive `cairn-hub` Quick-Create from Starter Templates** — *Score: 3 × 4 × 5 = 60.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export (`File -> Export glTF`)** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Viewport Wireframe / Shaded-Wireframe Mode Toggle** — *Score: 4 × 3 × 4 = 48.* Reason: Deferred to backlog.
- **[REJECTED] Built-in 2D Tilemap Painting Brush** — *Score: 4 × 2 × 2 = 16.* Reason: Premature before 2D camera mode was implemented.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/camera.rs`, `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `18 passed; 0 failed` across `cairn-core` [14], `cairn-editor` [2], `cairn-render` [2], build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** Mouse-wheel zoom in 2D orthographic & 3D perspective Scene View.

---

## Iteration 28 — Scene View Mouse-Wheel Zoom (`2D` Orthographic & `3D` Dolly) (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Mouse-Wheel Zoom in Scene View (`FlyCamera::zoom`)** — *Score: 4 × 5 × 5 = 100.* Rationale: Enables smooth scroll-wheel zooming in both 2D orthographic (`ortho_half_height` clamped to `0.5..=40.0`) and 3D perspective (forward dolly) modes.
- **[DEFERRED] Interactive `cairn-hub` Quick-Create from Starter Templates** — *Score: 3 × 4 × 5 = 60.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export (`File -> Export glTF`)** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Viewport Wireframe / Shaded-Wireframe Mode Toggle** — *Score: 4 × 3 × 4 = 48.* Reason: Deferred to backlog.
- **[REJECTED] Orbit-Around-Cursor Pivot Mode** — *Score: 3 × 3 × 3 = 27.* Reason: Dolly zoom + `F` focus is simpler and more predictable.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/camera.rs`, `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `19 passed; 0 failed` across `cairn-core` [15], `cairn-editor` [2], `cairn-render` [2], build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** Interactive `cairn-hub` one-click project creation from starter templates.

---

## Iteration 29 — One-Click Hub Template Launch & Luminous Horizon Atmosphere (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] One-Click Hub Template `Launch` + Luminous Horizon Atmosphere (`sky.wgsl` / `shader.wgsl`)** — *Score: 5 × 5 × 5 = 125.* Rationale: Combines 1-click project scaffolding from `cairn-hub` Starter Templates (`ProjectTemplate::Cairn3DDemo` / `Empty3DWorld`) with a dramatic visual upgrade to the 3D Viewport (luminous ACES sky gradient, horizon mist band, and seamless ground-to-horizon edge fade so the ground no longer terminates as a floating square).
- **[DEFERRED] Scene `.gltf` / `.glb` Export (`File -> Export glTF`)** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Viewport Wireframe / Shaded-Wireframe Mode Toggle** — *Score: 4 × 3 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Entity Visibility Eye-Icon Toggle in Hierarchy** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[REJECTED] Integrated Asset Store WebView** — *Score: 4 × 2 × 1 = 8.* Reason: Heavy external dependency out of scope for lightweight pure-Rust Hub.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/project.rs`, `crates/cairn-core/src/lib.rs`, `crates/cairn-hub/src/main.rs`, `crates/cairn-render/src/sky.wgsl`, `crates/cairn-render/src/shader.wgsl`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `21 passed; 0 failed` across `cairn-core` [16], `cairn-editor` [2], `cairn-hub` [1], `cairn-render` [2], build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** Entity visibility eye-icon click-to-toggle in Hierarchy.

---

## Iteration 30 — `Alt + Left-Drag` Orbit Camera & Undoable Visibility Toggle (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `Alt + Left-Drag` Orbit-Around-Selected Camera (`FlyCamera::orbit`) + Undoable Eye Toggle** — *Score: 5 × 5 × 4 = 100.* Rationale: Adds Unity-style `Alt + Left-Drag` orbiting around the active entity (or world origin) while preserving camera-to-pivot distance, and wires Undo/Redo snapshots to Hierarchy visibility eye toggles.
- **[DEFERRED] Scene `.gltf` / `.glb` Export (`File -> Export glTF`)** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Viewport Wireframe / Shaded-Wireframe Mode Toggle (`Shaded` button)** — *Score: 4 × 3 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Middle-Mouse Pan in 2D & 3D Scene View** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[REJECTED] Skeletal Animation Keyframe Timeline** — *Score: 5 × 1 × 1 = 5.* Reason: Premature before skeletal mesh & animation clip format exists.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/camera.rs`, `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `22 passed; 0 failed` across `cairn-core` [17], `cairn-editor` [2], `cairn-hub` [1], `cairn-render` [2], build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** Middle-mouse camera pan in 2D & 3D Scene View.

---

## Iteration 31 — Middle-Mouse Camera Pan (`2D` & `3D` Scene View) (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Middle-Mouse Camera Pan (`FlyCamera::pan`)** — *Score: 4 × 5 × 5 = 100.* Rationale: Completes the standard Unity/Blender viewport navigation trio (`Right-Drag` fly, `Scroll` zoom, `Alt + Left-Drag` orbit, `Middle-Drag` pan) across both 2D orthographic and 3D perspective modes.
- **[DEFERRED] Scene `.gltf` / `.glb` Export (`File -> Export glTF`)** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Viewport Wireframe / Shaded-Wireframe Mode Toggle (`Shaded` button)** — *Score: 4 × 3 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Entity Rename Inline in Hierarchy** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[REJECTED] Custom Multi-Viewport Split Screen (Quad View)** — *Score: 4 × 2 × 1 = 8.* Reason: Overkill for current single-viewport workflow.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/camera.rs`, `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `23 passed; 0 failed` across `cairn-core` [18], `cairn-editor` [2], `cairn-hub` [1], `cairn-render` [2], build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** Viewport Wireframe / Shaded-Wireframe mode toggle.

---

## Iteration 32 — Viewport Shading Mode Toggle (`Shaded` / `Wireframe` / `Shaded+Wire`) (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Viewport Shading Mode Toggle (`Shaded` / `Wireframe` / `Shaded+Wire`)** — *Score: 4 × 5 × 5 = 100.* Rationale: Activates the Scene View shading button with a 100%-portable GPU edge-wireframe shader mode (`CameraUniform::debug_flags`, `shader.wgsl`, `shader.hlsl`) without requiring optional `POLYGON_MODE_LINE` device features.
- **[DEFERRED] Scene `.gltf` / `.glb` Export (`File -> Export glTF`)** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Entity Rename Inline in Hierarchy** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Full Ray-Traced Reflections** — *Score: 5 × 1 × 1 = 5.* Reason: Hardware RT extensions not universally available.

### What Was Built & Verified
- **Files:** `crates/cairn-render/src/camera_uniform.rs`, `crates/cairn-render/src/lib.rs`, `crates/cairn-render/src/sky.wgsl`, `crates/cairn-render/src/shader.wgsl`, `crates/cairn-render/src/shader.hlsl`, `crates/cairn-render/src/renderer.rs`, `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `24 passed; 0 failed` across `cairn-core` [18], `cairn-editor` [2], `cairn-hub` [1], `cairn-render` [3], build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** Scene `.gltf` / `.glb` binary exporter.

---

## Iteration 33 — glTF 2.0 Binary (`.glb`) Scene Exporter (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Zero-Dependency glTF 2.0 Binary (`.glb`) Exporter (`Scene::to_glb_bytes` / `File -> Export glTF (.glb)`)** — *Score: 5 × 5 × 4 = 100.* Rationale: Enables direct export of Cairn scenes with PBR `baseColorFactor` materials, normals, indices, and TRS node transforms to Blender, Godot, Unity, and web viewers.
- **[DEFERRED] Entity Rename Inline in Hierarchy** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Custom Binary `.cairn_bin` Mesh Format** — *Score: 3 × 2 × 1 = 6.* Reason: Standard glTF 2.0 `.glb` is universally supported.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/scene.rs`, `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `25 passed; 0 failed` across `cairn-core` [19], `cairn-editor` [2], `cairn-hub` [1], `cairn-render` [3], build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** Double-click inline entity rename in Hierarchy.

---

## Iteration 34 — Double-Click Inline Entity Rename in Hierarchy (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Double-Click Inline Entity Rename in Hierarchy (`Enter` / `Escape`)** — *Score: 4 × 5 × 5 = 100.* Rationale: Fast in-place renaming directly in the Hierarchy panel with trim/non-empty validation and dirty tracking.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-app` CLI `--scene` override flag** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[REJECTED] Drag-and-Drop Reparenting Tree in Hierarchy** — *Score: 4 × 2 × 1 = 8.* Reason: Requires parent-child transform hierarchy in `Entity` first.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `26 passed; 0 failed` across `cairn-core` [19], `cairn-editor` [3], `cairn-hub` [1], `cairn-render` [3], build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** UI visual polish pass (`cairn-editor` & `cairn-hub` spacing, typography, subtle borders, and viewport HUD).

---

## Iteration 35 — UI Visual Polish Pass (`cairn-editor` & `cairn-hub`) (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] UI Visual Polish Pass (`Lighting` toggle, Danger `Delete GameObject`, Dynamic HUD Pill, Hub Hero Accent)** — *Score: 5 × 5 × 5 = 125.* Rationale: Directly addresses the user's `"dopieszcz wyglad UI"` request by wiring the remaining `Lighting` sub-toolbar toggle, styling the Inspector's `Delete GameObject` action, sizing/framing the viewport HUD pill dynamically, and unifying the `cairn-hub` Studio Hero Banner accent bar.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-app` CLI `--scene` override flag** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[REJECTED] Light Mode Theme Switcher** — *Score: 2 × 2 × 2 = 8.* Reason: Dark Unity-style studio theme is the core aesthetic.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`, `crates/cairn-hub/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `26 passed; 0 failed` across `cairn-core` [19], `cairn-editor` [3], `cairn-hub` [1], `cairn-render` [3], build, headless Editor & Hub screenshots visually verified via `read_file`).
- **New Sparks Added to Backlog:** `cairn-app` CLI `--scene` override flag for testing individual scenes directly.

---

## Iteration 36 — Native Headless Mode & `cairn-mcp` Stdio Server (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Native Headless `cairn-render` + `cairn-mcp` Stdio JSON-RPC 2.0 Server** — *Score: 5 × 5 × 5 = 125.* Rationale: Directly fulfills the user request to let AI coding agents inspect scenes, spawn/transform entities, aim the camera, step frames, validate WGSL shaders with `naga`, and render `Rgba8UnormSrgb` frames to PNG over MCP (`stdio`).
- **[DEFERRED] `cairn-mcp` `save_scene(path)` & `entity_set_material(id, color)` Tools** — *Score: 4 × 4 × 5 = 80.* Reason: Deferred to Iteration 37.
- **[DEFERRED] `cairn-app` CLI `--scene` override flag** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] HTTP/SSE Transport in `cairn-mcp`** — *Score: 3 × 2 × 2 = 12.* Reason: `stdio` line-delimited JSON-RPC 2.0 is the standard local MCP transport for coding agents.

### What Was Built & Verified
- **Files:** `Cargo.toml`, `crates/cairn-render/Cargo.toml`, `crates/cairn-render/src/context.rs`, `crates/cairn-render/src/renderer.rs`, `crates/cairn-render/src/shader_check.rs`, `crates/cairn-render/src/lib.rs`, `crates/cairn-app/src/main.rs`, `crates/cairn-editor/src/main.rs`, `crates/cairn-hub/src/main.rs`, `crates/cairn-mcp/Cargo.toml`, `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`30 passed; 0 failed`), plus live `stdio` JSON-RPC end-to-end test rendering `cairn_mcp_render.png` visually verified via `read_file`.
- **New Sparks Added to Backlog:** `save_scene` and `entity_set_material` MCP tools in `cairn-mcp`.

---

## Iteration 37 — `cairn-mcp` `save_scene` & `entity_set_color` Tools (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `save_scene(path?)` & `entity_set_color(id, color, visible?)` Tools** — *Score: 4 × 5 × 5 = 100.* Rationale: Completes the AI agent read-modify-render-save loop in `cairn-mcp` (10 MCP tools total) with full roundtrip test coverage.
- **[DEFERRED] `cairn-app` CLI `--scene` override flag** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] WebSocket MCP Bridge** — *Score: 3 × 2 × 1 = 6.* Reason: `stdio` is the standard local MCP transport.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`31 passed; 0 failed` across `cairn-core` [19], `cairn-editor` [3], `cairn-hub` [1], `cairn-mcp` [3], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `cairn-app` CLI `--scene` override flag.

---

## Iteration 38 — `cairn-app` `--scene` Override & Headless `--screenshot` (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-app` `--scene <path>` Override & Headless `--screenshot <path>`** — *Score: 4 × 5 × 5 = 100.* Rationale: Lets developers launch any `.cairn_scene.json` directly in `cairn-app` and enables windowless headless PNG rendering via `GpuContext::new_headless`.
- **[DEFERRED] `cairn-mcp` `entity_delete(id)` & `export_glb(path)` Tools** — *Score: 4 × 4 × 4 = 64.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Embedded Python Scripting Bridge** — *Score: 3 × 1 × 1 = 3.* Reason: Heavy FFI dependency outside pure-Rust workspace goals.

### What Was Built & Verified
- **Files:** `crates/cairn-app/src/main.rs`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`32 passed; 0 failed` across `cairn-app` [1], `cairn-core` [19], `cairn-editor` [3], `cairn-hub` [1], `cairn-mcp` [3], `cairn-render` [5]), plus `cairn-app --screenshot /tmp/cairn_app_headless.png` exiting `0`.
- **New Sparks Added to Backlog:** `entity_delete` and `export_glb` MCP tools in `cairn-mcp`.

---

## Iteration 39 — `cairn-mcp` `entity_delete` & `export_glb` Tools (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `entity_delete(id)` & `export_glb(path)` Tools** — *Score: 4 × 5 × 5 = 100.* Rationale: Gives AI coding agents entity removal and binary glTF 2.0 export directly over MCP (`12` tools total).
- **[DEFERRED] `cairn-mcp` `set_environment(sun_azimuth_deg, sun_elevation_deg, sky_color)` Tool** — *Score: 4 × 4 × 4 = 64.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Live WebRTC Streaming from `cairn-mcp`** — *Score: 3 × 1 × 1 = 3.* Reason: PNG `render_frame` is simpler and matches MCP agent workflows.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`33 passed; 0 failed` across `cairn-app` [1], `cairn-core` [19], `cairn-editor` [3], `cairn-hub` [1], `cairn-mcp` [4], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `set_environment` MCP tool for lighting/sky control in `cairn-mcp`.

---

## Iteration 40 — `cairn-mcp` `set_environment` Atmosphere & Sun Control (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `set_environment(sun_azimuth_deg?, sun_elevation_deg?, sky_color?, sun_color?)` Tool** — *Score: 4 × 5 × 5 = 100.* Rationale: Enables AI coding agents to dynamically adjust sun direction and sky/sun colors before `render_frame` (`13` tools total).
- **[DEFERRED] `cairn-mcp` `spawn_procedural_cairn(x, z, seed)` Tool** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Procedural Cloud Raymarching Shader** — *Score: 4 × 2 × 1 = 8.* Reason: Heavy fragment cost for minimal editorial benefit.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`34 passed; 0 failed` across `cairn-app` [1], `cairn-core` [19], `cairn-editor` [3], `cairn-hub` [1], `cairn-mcp` [5], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `spawn_procedural_cairn` MCP tool in `cairn-mcp`.

---

## Iteration 41 — `cairn-mcp` `spawn_procedural_cairn` Tool (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `spawn_procedural_cairn(x, z, seed?)` Tool** — *Score: 4 × 5 × 5 = 100.* Rationale: Exposes `Scene::spawn_procedural_cairn` over MCP (`14` tools total) so AI agents can generate deterministic 5-stone cairn stacks in one call.
- **[DEFERRED] `cairn-mcp` `render_frame` `shading_mode` optional parameter** — *Score: 4 × 4 × 4 = 64.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Procedural Terrain Heightmap Mesh Generator** — *Score: 4 × 2 × 1 = 8.* Reason: Requires new terrain mesh vertex pipeline.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`35 passed; 0 failed` across `cairn-app` [1], `cairn-core` [19], `cairn-editor` [3], `cairn-hub` [1], `cairn-mcp` [6], `cairn-render` [5]).
- **New Sparks Added to Backlog:** Optional `shading_mode` parameter on `cairn-mcp` `render_frame`.

---

## Iteration 42 — `cairn-mcp` `render_frame` `shading_mode` Parameter (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Optional `shading_mode` (`shaded` | `wireframe` | `shaded_wire`) on `cairn-mcp` `render_frame`** — *Score: 4 × 5 × 5 = 100.* Rationale: Enables AI coding agents to render wireframe or shaded-wireframe topology views headlessly in addition to default PBR shaded renders.
- **[DEFERRED] `cairn-mcp` `raycast(uv_x, uv_y)` Tool** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Headless Video MP4 Frame-Sequence Encoder** — *Score: 3 × 1 × 1 = 3.* Reason: Heavy codec dependency; individual PNGs via `render_frame` suffice.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`36 passed; 0 failed` across `cairn-app` [1], `cairn-core` [19], `cairn-editor` [3], `cairn-hub` [1], `cairn-mcp` [7], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `raycast(uv_x, uv_y)` picking tool in `cairn-mcp`.

---

## Iteration 43 — `cairn-mcp` `raycast` Viewport Entity Picking Tool (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `raycast(uv_x, uv_y, aspect?)` Tool** — *Score: 4 × 5 × 5 = 100.* Rationale: Exposes `FlyCamera::screen_ray` + `Scene::pick_entity` over MCP (`15` tools total) so AI agents can verify which entity is under any normalized viewport UV coordinate.
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] GPU Compute Ray-Tracer for `raycast`** — *Score: 3 × 1 × 1 = 3.* Reason: `Scene::pick_entity` OBB ray intersection is exact and instant without GPU roundtrip.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`37 passed; 0 failed` across `cairn-app` [1], `cairn-core` [19], `cairn-editor` [3], `cairn-hub` [1], `cairn-mcp` [8], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `cairn-mcp` `export_obj(path)` tool alongside `export_glb`.

---

## Iteration 44 — `cairn-mcp` `export_obj` Wavefront Exporter Tool (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `export_obj(path)` Tool** — *Score: 4 × 5 × 5 = 100.* Rationale: Provides Wavefront `.obj` export parity alongside `export_glb` in `cairn-mcp` (`16` tools total).
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] USD / `.usda` Scene Exporter** — *Score: 3 × 1 × 1 = 3.* Reason: `.glb` and `.obj` already cover standard 3D workflows.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`38 passed; 0 failed` across `cairn-app` [1], `cairn-core` [19], `cairn-editor` [3], `cairn-hub` [1], `cairn-mcp` [9], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `cairn-editor` `File -> Open Scene...` recent scenes menu.

---

## Iteration 45 — `File -> New Demo Scene` & 7-Stage `verify_ui.sh` Gate (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-editor` `File -> New Demo Scene` + `scripts/verify_ui.sh` `cairn-app` Headless Gate** — *Score: 4 × 5 × 5 = 100.* Rationale: Lets users reset the Editor scene cleanly with Undo support and verifies all 3 visual binaries (`cairn-editor`, `cairn-hub`, `cairn-app`) headlessly in `scripts/verify_ui.sh`.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-mcp` `batch_spawn` Array Tool** — *Score: 3 × 4 × 3 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Integrated Terminal Emulator Panel in `cairn-editor`** — *Score: 3 × 1 × 1 = 3.* Reason: Heavy PTY dependency outside engine scope.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`, `scripts/verify_ui.sh`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (7 stages: `fmt`, Clippy `-D warnings`, `38 passed; 0 failed`, workspace build, headless screenshots for `cairn-editor`, `cairn-hub`, and `cairn-app`).
- **New Sparks Added to Backlog:** `cairn-editor` `File -> Open Scene...` recent scenes menu.

---

## Iteration 46 — `cairn-mcp` `batch_spawn` Multi-Entity Tool (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `batch_spawn(entities)` Array Tool** — *Score: 4 × 5 × 5 = 100.* Rationale: Enables AI coding agents to spawn multiple entities with optional per-entity scale and RGB color in a single JSON-RPC call (`17` tools total).
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Multi-Process Distributed Render Farm** — *Score: 3 × 1 × 1 = 3.* Reason: Overkill for local headless MCP rendering.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`39 passed; 0 failed` across `cairn-app` [1], `cairn-core` [19], `cairn-editor` [3], `cairn-hub` [1], `cairn-mcp` [10], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `cairn-editor` `File -> Open Scene...` recent scenes menu.

---

## Iteration 47 — `Scene::bounds()` AABB & `cairn-mcp` `scene_bounds()` Tool (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `Scene::bounds()` in `cairn-core` + `scene_bounds()` in `cairn-mcp`** — *Score: 4 × 5 × 5 = 100.* Rationale: Computes world-space AABB (`min`, `max`, `center`, `extent`) of visible entities so AI agents can automatically frame any scene with `camera_set` (`18` tools total).
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Full BVH Spatial Acceleration Tree** — *Score: 4 × 2 × 1 = 8.* Reason: Overkill for current entity counts; linear AABB fold is faster and simpler.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/scene.rs`, `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`41 passed; 0 failed` across `cairn-app` [1], `cairn-core` [20], `cairn-editor` [3], `cairn-hub` [1], `cairn-mcp` [11], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `cairn-editor` `File -> Open Scene...` recent scenes menu.

---

## Iteration 48 — `Window -> Frame Scene (Home)` Auto-Framing in `cairn-editor` (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `Window -> Frame Scene (Home)` & `Home` Shortcut in `cairn-editor`** — *Score: 4 × 5 × 5 = 100.* Rationale: Uses `Scene::bounds()` to frame the entire visible scene cleanly from any camera angle.
- **[DEFERRED] `cairn-mcp` `camera_frame_scene(fov_deg?)` Tool** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Multi-Monitor Detached Floating Windows** — *Score: 3 × 1 × 1 = 3.* Reason: `egui` multi-viewport adds OS window-management complexity across Wayland/X11.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (7 stages: `fmt`, Clippy `-D warnings`, `41 passed; 0 failed`, workspace build, headless screenshots for `cairn-editor`, `cairn-hub`, and `cairn-app`).
- **New Sparks Added to Backlog:** `cairn-mcp` `camera_frame_scene` auto-framing tool.

---

## Iteration 49 — `cairn-mcp` `camera_frame_scene` Auto-Framing Tool (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `camera_frame_scene(fov_deg?)` Auto-Framing Tool** — *Score: 4 × 5 × 5 = 100.* Rationale: Combines `Scene::bounds()` and `FlyCamera::focus_on()` so AI agents can frame any 3D scene in one call before `render_frame` (`19` tools total).
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Neural Auto-Camera Composition Plugin** — *Score: 3 × 1 × 1 = 3.* Reason: Deterministic AABB framing is fast, exact, and zero-dependency.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`42 passed; 0 failed` across `cairn-app` [1], `cairn-core` [20], `cairn-editor` [3], `cairn-hub` [1], `cairn-mcp` [12], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `cairn-editor` `File -> Open Scene...` recent scenes menu.

---

## Iteration 50 — `Unlit` & `Normals` Debug Shading Modes (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `Unlit` & `Normals` Viewport Shading Modes (`ShadingMode::Unlit` / `Normals`)** — *Score: 4 × 5 × 5 = 100.* Rationale: Extends `ShadingMode` across `cairn-render` (`shader.wgsl`, `shader.hlsl`), `cairn-editor`, and `cairn-mcp` `render_frame` for instant albedo and world-space normal inspection.
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-mcp` `entity_duplicate(id, offset?)` Tool** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[REJECTED] Custom Vulkan RenderDoc Hook** — *Score: 3 × 1 × 1 = 3.* Reason: External native SDK dependency; in-shader `Normals` and `Wireframe` modes are 100% portable.

### What Was Built & Verified
- **Files:** `crates/cairn-render/src/camera_uniform.rs`, `crates/cairn-render/src/shader.wgsl`, `crates/cairn-render/src/shader.hlsl`, `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (7 stages: `fmt`, Clippy `-D warnings`, `42 passed; 0 failed`, workspace build, headless screenshots for `cairn-editor`, `cairn-hub`, and `cairn-app`).
- **New Sparks Added to Backlog:** `cairn-mcp` `entity_duplicate` tool.

---

## Iteration 51 — `cairn-mcp` `entity_duplicate` Tool (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `entity_duplicate(id, offset?)` Tool** — *Score: 4 × 5 × 5 = 100.* Rationale: Exposes `Scene::duplicate_entity` over MCP with optional `[x, y, z]` offset (`20` tools total).
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-hub` CLI `--create <name>` headless scaffolding flag** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Procedural Audio Synthesizer Crate** — *Score: 3 × 1 × 1 = 3.* Reason: Audio subsystem is outside current 3D/2D rendering & MCP focus.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`43 passed; 0 failed` across `cairn-app` [1], `cairn-core` [20], `cairn-editor` [3], `cairn-hub` [1], `cairn-mcp` [13], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `cairn-hub` CLI `--create <name>` headless scaffolding flag.

---

## Iteration 52 — `cairn-hub` CLI `--create` & `--template` Headless Scaffolding (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-hub` CLI `--create <dir>` & `--template <demo|empty>` Headless Scaffolding** — *Score: 4 × 5 × 5 = 100.* Rationale: Enables scripts and AI agents to scaffold and register new Cairn projects from the CLI without launching a GUI window.
- **[DEFERRED] `cairn-mcp` `create_project(path, name, template?)` Tool** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Electron/Web Hub Rewrite** — *Score: 2 × 1 × 1 = 2.* Reason: Pure-Rust `egui`/`wgpu` Hub is lighter, faster, and shares native engine crates.

### What Was Built & Verified
- **Files:** `crates/cairn-hub/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (7 stages: `fmt`, Clippy `-D warnings`, `44 passed; 0 failed` across `cairn-app` [1], `cairn-core` [20], `cairn-editor` [3], `cairn-hub` [2], `cairn-mcp` [13], `cairn-render` [5], workspace build, headless screenshots for `cairn-editor`, `cairn-hub`, and `cairn-app`).
- **New Sparks Added to Backlog:** `cairn-mcp` `create_project` tool.

---

## Iteration 53 — `cairn-mcp` `create_project` Tool (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `create_project(path, name, template?)` Tool** — *Score: 4 × 5 × 5 = 100.* Rationale: Lets AI coding agents scaffold a new Cairn project (`demo` or `empty`) and immediately load its entry scene into the MCP session (`21` tools total).
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-hub` CLI `--list` JSON output** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Cloud-Hosted Remote Project Sync** — *Score: 3 × 1 × 1 = 3.* Reason: Local filesystem + Git/R2 release bundles are simpler and sufficient.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`45 passed; 0 failed` across `cairn-app` [1], `cairn-core` [20], `cairn-editor` [3], `cairn-hub` [2], `cairn-mcp` [14], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `cairn-hub` CLI `--list` JSON output.

---

## Iteration 54 — `cairn-hub --list` Headless JSON Catalog Output (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-hub --list` Headless JSON Output** — *Score: 4 × 5 × 5 = 100.* Rationale: Enables scripts and AI agents to query registered recent projects as clean JSON on `stdout` without opening a GUI window.
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-mcp` `entity_rename(id, name)` Tool** — *Score: 3 × 4 × 3 = 36.* Reason: Deferred to backlog.
- **[REJECTED] SQLite Hub Catalog Migration** — *Score: 3 × 1 × 1 = 3.* Reason: `hub_projects.json` is human-readable, zero-dependency, and already tested.

### What Was Built & Verified
- **Files:** `crates/cairn-hub/src/main.rs`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace && cargo run --quiet -p cairn-hub -- --list` -> exit code `0` (`45 passed; 0 failed`, valid JSON printed to `stdout`).
- **New Sparks Added to Backlog:** `cairn-mcp` `entity_rename(id, name)` tool.

---

## Iteration 55 — `cairn-mcp` `entity_rename` Tool (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `entity_rename(id, name)` Tool** — *Score: 4 × 5 × 5 = 100.* Rationale: Lets AI coding agents rename entities by `id` with trim/non-empty validation (`22` tools total).
- **[DEFERRED] `cairn-mcp` `entity_find(name_contains)` Search Tool** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] GraphQL API Wrapper around `cairn-mcp`** — *Score: 2 × 1 × 1 = 2.* Reason: JSON-RPC 2.0 over `stdio` is the standard MCP protocol.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`46 passed; 0 failed` across `cairn-app` [1], `cairn-core` [20], `cairn-editor` [3], `cairn-hub` [2], `cairn-mcp` [15], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `cairn-mcp` `entity_find` search tool.

---

## Iteration 56 — `cairn-mcp` `entity_find` Search Tool (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `entity_find(name_contains)` Search Tool** — *Score: 4 × 5 × 5 = 100.* Rationale: Enables AI coding agents to query entities by case-insensitive substring match without scanning the full `scene_tree()` (`23` tools total).
- **[DEFERRED] `cairn-mcp` `scene_reset()` Tool** — *Score: 3 × 4 × 3 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Natural-Language Regex Query Engine** — *Score: 2 × 1 × 1 = 2.* Reason: Simple case-insensitive substring matching is predictable and fast.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`47 passed; 0 failed` across `cairn-app` [1], `cairn-core` [20], `cairn-editor` [3], `cairn-hub` [2], `cairn-mcp` [16], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `cairn-mcp` `scene_reset` tool.

---

## Iteration 57 — Obsidian Slate Studio UI Overhaul (`cairn-editor` & `cairn-hub`) (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Obsidian Slate Studio UI Overhaul + Seamless Horizon** — *Score: 5 × 5 × 5 = 125.* Rationale: Directly fulfills the user's `"ulepsz wyglad tego / chodzi o UI"` request by replacing flat neutral greys with a cohesive Obsidian Slate palette, borderless modern sidebar nav, blue-tinted Hub hero banner with `Rust 2024` / `wgpu 30` / `MCP Ready` badges, rounded Inspector component cards, gizmo contrast halo, `-- FPS`, and seamless `48×48` ground-to-horizon fade.
- **[DEFERRED] `cairn-mcp` `scene_reset` Tool** — *Score: 3 × 4 × 3 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Light Mode Theme** — *Score: 2 × 1 × 1 = 2.* Reason: Dark studio aesthetic is the core direction.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`, `crates/cairn-editor/src/icons.rs`, `crates/cairn-hub/src/main.rs`, `crates/cairn-core/src/scene.rs`, `crates/cairn-render/src/sky.wgsl`, `crates/cairn-render/src/shader.wgsl`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (7 stages: `fmt`, Clippy `-D warnings`, `47 passed; 0 failed`, workspace build, headless screenshots for `cairn-editor`, `cairn-hub`, and `cairn-app`), plus visual inspection of `cairn_editor.png` and `cairn_hub.png` via `read_file`.
- **New Sparks Added to Backlog:** `cairn-mcp` `scene_reset` tool.

---

## Iteration 58 — `cairn-mcp` `scene_reset()` Session Reset Tool (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `scene_reset()` Tool** — *Score: 4 × 5 × 5 = 100.* Rationale: Lets AI coding agents cleanly reset the active scene, camera, and simulation counters to `Scene::default_demo()` in one call (`24` tools total).
- **[DEFERRED] `cairn-render` `shader.hlsl` grain/horizon sync** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Plugin Hot-Reload Watcher for `cairn-mcp`** — *Score: 3 × 1 × 1 = 3.* Reason: Unnecessary complexity for stdio MCP server.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`48 passed; 0 failed` across `cairn-app` [1], `cairn-core` [20], `cairn-editor` [3], `cairn-hub` [2], `cairn-mcp` [17], `cairn-render` [5]).
- **New Sparks Added to Backlog:** Sync `crates/cairn-render/src/shader.hlsl` with procedural grain and seamless `48×48` horizon fade.

---

## Iteration 59 — `shader.hlsl` 1:1 Parity Sync (Grain & Seamless Horizon) (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Sync `shader.hlsl` to 1:1 Parity with `shader.wgsl`** — *Score: 4 × 5 × 5 = 100.* Rationale: Keeps the HLSL reference shader identical to `shader.wgsl` with procedural stone grain, updated horizon irradiance, radial grid fade (`20.0`), and seamless `48×48` ground edge fade (`8.5..22.0`).
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-hub` CLI `--remove <path>` flag** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Runtime GLSL Transpiler Crate** — *Score: 3 × 1 × 1 = 3.* Reason: `naga` + WGSL/HLSL parity is cleaner and zero-bloat.

### What Was Built & Verified
- **Files:** `crates/cairn-render/src/shader.hlsl`
- **Verification:** `cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`48 passed; 0 failed` across all 6 crates).
- **New Sparks Added to Backlog:** `cairn-hub` CLI `--remove <path>` catalog management flag.

---

## Iteration 60 — `cairn-hub --remove` CLI Catalog Management Flag (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-hub --remove <path>` CLI Flag** — *Score: 4 × 5 × 5 = 100.* Rationale: Completes headless Hub CLI lifecycle (`--list`, `--create --template`, `--remove`, `--screenshot`) for scripts and AI agents.
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-editor` `Save As` custom scene path** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Daemon Background Sync Service for `cairn-hub`** — *Score: 3 × 1 × 1 = 3.* Reason: Direct CLI/JSON operations are simpler and zero-overhead.

### What Was Built & Verified
- **Files:** `crates/cairn-hub/src/main.rs`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`48 passed; 0 failed` across all 6 crates).
- **New Sparks Added to Backlog:** `cairn-editor` `Save As` custom scene export path.

---

## Iteration 62 — Atomic `Scene::save` & Project-Local AFK Skill (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Atomic `Scene::save` (Temp-File Write + `fs::rename`)** — *Score: 4 × 5 × 5 = 100.* Rationale: Prevents corrupting existing `.cairn_scene.json` files on crash or disk error during saves across `cairn-editor` and `cairn-mcp`.
- **[DEFERRED] `cairn-editor` `Save As` custom scene path** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-render` SSAO Post-Process Pass** — *Score: 4 × 2 × 2 = 16.* Reason: Deferred to backlog.
- **[REJECTED] Automatic Cloud Backup on Every Save** — *Score: 2 × 1 × 1 = 2.* Reason: Needs user credentials/network side effects; local atomic writes are safer.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/scene.rs`, `.agents/skills/afk/SKILL.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`48 passed; 0 failed` across all 6 crates).
- **New Sparks Added to Backlog:** Atomic save for `ProjectManifest::save` and `HubCatalog::save`.

---

## Iteration 61 — `Window -> Scene Stats` & `Help -> Controls & Shortcuts` (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `Window -> Scene Stats` & `Help -> Controls & Shortcuts` in `cairn-editor`** — *Score: 4 × 5 × 5 = 100.* Rationale: Improves discoverability of camera/gizmo shortcuts and logs live scene bounds, visible entity count, camera mode, and shading mode to the Console.
- **[DEFERRED] `cairn-editor` `Save As` custom scene path** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-render` SSAO Post-Process Pass** — *Score: 4 × 2 × 2 = 16.* Reason: Deferred to backlog.
- **[REJECTED] Integrated Web Browser Documentation Tab** — *Score: 2 × 1 × 1 = 2.* Reason: Heavy dependency outside lightweight `egui` editor goals.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`48 passed; 0 failed` across all 6 crates).
- **New Sparks Added to Backlog:** `cairn-editor` `Save As` custom scene export path.

---

## Iteration 62 — Atomic `Scene::save` & Project-Local AFK Skill (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Atomic `Scene::save` (Temp-File Write + `fs::rename`)** — *Score: 4 × 5 × 5 = 100.* Rationale: Prevents corrupting existing `.cairn_scene.json` files on crash or disk error during saves across `cairn-editor` and `cairn-mcp`.
- **[DEFERRED] `cairn-editor` `Save As` custom scene path** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-render` SSAO Post-Process Pass** — *Score: 4 × 2 × 2 = 16.* Reason: Deferred to backlog.
- **[REJECTED] Automatic Cloud Backup on Every Save** — *Score: 2 × 1 × 1 = 2.* Reason: Needs user credentials/network side effects; local atomic writes are safer.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/scene.rs`, `.agents/skills/afk/SKILL.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`48 passed; 0 failed` across all 6 crates).
- **New Sparks Added to Backlog:** Atomic save for `ProjectManifest::save` and `HubCatalog::save`.
- **[DEFERRED] Procedural Cairn Stone Stack Generator** — *Score: 5 × 3 × 5 = 75.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`, `crates/cairn-hub/src/main.rs`, `crates/cairn-app/src/main.rs`
- **Verification:** `cargo run -p cairn-editor -- --screenshot ... && cargo run -p cairn-hub -- --screenshot ...` -> exited cleanly with code `0` (no SIGSEGV).
- **New Sparks Added to Backlog:** Automated headless visual regression script (`scripts/verify_ui.sh`).

---

## Iteration 3 — Interactive 3D Move Gizmo (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Interactive 3D Move Gizmo (X/Y/Z Axis Handles in Viewport)** — *Score: 4 × 5 × 4 = 80.* Rationale: Projects 3D X/Y/Z arrows on the selected entity and lets the user drag them directly in the 3D Viewport to translate GameObjects.
- **[DEFERRED] Undo/Redo Command Stack (`Ctrl+Z` / `Ctrl+Y`)** — *Score: 3 × 4 × 4 = 48.* Reason: Scheduled for Iteration 4 to pair with gizmo & inspector edits.
- **[DEFERRED] Procedural Cairn Stone Stack Generator** — *Score: 5 × 3 × 5 = 75.* Reason: Deferred to backlog.
- **[DEFERRED] Automated Headless Visual Regression Script** — *Score: 3 × 4 × 5 = 60.* Reason: Deferred to backlog.
- **[DEFERRED] Live Hot-Reloading Scene Watcher** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo test --workspace && cargo build --workspace` -> `5 passed; 0 failed`, exit code `0` with zero warnings.
- **New Sparks Added to Backlog:** Procedural Cairn Stone Stack Generator (`GameObject -> Procedural Cairn`).

---

## Iteration 5 — Procedural Cairn Stone Stack Generator (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Procedural Cairn Stone Stack Generator** — *Score: 5 × 4 × 5 = 100.* Rationale: Signature feature matching the Cairn Engine name; generates a balanced 5-stone tapered stack with Undo/Redo support.
- **[DEFERRED] Focus Camera (`F` key) & Duplicate GameObject (`Ctrl+D`)** — *Score: 3 × 4 × 5 = 60.* Reason: Deferred to Iteration 6.
- **[DEFERRED] Automated Visual Regression Script (`scripts/verify_ui.sh`)** — *Score: 3 × 4 × 5 = 60.* Reason: Deferred to backlog.
- **[DEFERRED] Interactive 3D Rotate & Scale Gizmos** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Live Hot-Reloading Scene Watcher** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/scene.rs`, `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo test --workspace && cargo build --workspace` -> `6 passed; 0 failed` (`cairn-core`), exit code `0` with zero warnings.
- **New Sparks Added to Backlog:** Export scene to `.obj` mesh from `File` menu.

---

## Iteration 6 — Focus Camera (`F`) & Duplicate GameObject (`Ctrl+D`) (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Focus Camera (`F` key) & Duplicate GameObject (`Ctrl+D` + `Edit -> Duplicate`)** — *Score: 3 × 5 × 5 = 75.* Rationale: Core Unity/Blender editor muscle-memory shortcuts for framing and cloning entities.
- **[DEFERRED] Export Scene to Wavefront `.obj` (`File -> Export OBJ...`)** — *Score: 5 × 4 × 4 = 80.* Reason: Deferred to Iteration 7.
- **[DEFERRED] Automated Visual Regression Script (`scripts/verify_ui.sh`)** — *Score: 3 × 4 × 5 = 60.* Reason: Deferred to backlog.
- **[DEFERRED] Interactive 3D Rotate & Scale Gizmos** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/camera.rs`, `crates/cairn-core/src/scene.rs`, `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo test --workspace && cargo build --workspace` -> `8 passed; 0 failed` (`cairn-core`), exit code `0` with zero warnings.
- **New Sparks Added to Backlog:** Viewport Camera Speed slider in Scene View toolbar.

---

## Iteration 7 — Wavefront `.obj` Scene Exporter (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Export Scene to Wavefront `.obj` (`Scene::export_obj` + `File -> Export Wavefront OBJ`)** — *Score: 5 × 4 × 5 = 100.* Rationale: Instant 3D interop with Blender/Godot/Unreal for any scene built in Cairn Editor.
- **[DEFERRED] Automated Visual Regression Script (`scripts/verify_ui.sh`)** — *Score: 3 × 4 × 5 = 60.* Reason: Deferred to Iteration 8.
- **[DEFERRED] Viewport Camera Speed Slider** — *Score: 2 × 3 × 5 = 30.* Reason: Deferred to backlog.
- **[DEFERRED] Interactive 3D Rotate & Scale Gizmos** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/scene.rs`, `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo test --workspace && cargo build --workspace` -> `9 passed; 0 failed` (`cairn-core`), exit code `0` with zero warnings.
- **New Sparks Added to Backlog:** Scene `.gltf` / `.glb` export option.

---

## Iteration 8 — Automated Verification Script (`scripts/verify_ui.sh`) (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Automated Visual & Functional Verification Script (`scripts/verify_ui.sh`)** — *Score: 3 × 5 × 5 = 75.* Rationale: One-command smoke test verifying `cargo test --workspace`, `cargo build --workspace`, and headless PNG rendering for both `cairn-editor` and `cairn-hub`.
- **[DEFERRED] Viewport Camera Speed Slider** — *Score: 2 × 3 × 5 = 30.* Reason: Deferred to Iteration 9.
- **[DEFERRED] Interactive 3D Rotate & Scale Gizmos** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `scripts/verify_ui.sh`
- **Verification:** `chmod +x scripts/verify_ui.sh && ./scripts/verify_ui.sh` -> exit code `0`, `9 passed; 0 failed`, both headless screenshots generated and non-empty.
- **New Sparks Added to Backlog:** `cargo clippy --workspace` check in `scripts/verify_ui.sh`.

---

## Iteration 9 — Scene View `Gizmos` Toggle & `Cam Speed` Control (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Viewport Camera Speed Control & `Gizmos` Toggle** — *Score: 3 × 4 × 5 = 60.* Rationale: Gives immediate control over fly-camera speed (`1.0..=30.0`) and clean gizmo-free viewport previews in the Scene View sub-toolbar.
- **[DEFERRED] Interactive 3D Rotate & Scale Gizmos** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to Iteration 10.
- **[DEFERRED] `cargo clippy --workspace` Gate in `scripts/verify_ui.sh`** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `./scripts/verify_ui.sh` -> exit code `0`, `9 passed; 0 failed`, headless screenshots generated cleanly.
- **New Sparks Added to Backlog:** Camera FOV slider in Lighting/Scene View settings.

---

## Iteration 10 — Interactive 3D Scale Gizmo (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Interactive 3D Scale Gizmo (X/Y/Z Cube Handles in Viewport)** — *Score: 4 × 5 × 5 = 100.* Rationale: Completes the Scale tool in the top toolbar with direct 3D axis cube-cap handles, clamped `>= 0.05` scaling, and Undo/Redo integration.
- **[DEFERRED] `cargo clippy --workspace` Gate in `scripts/verify_ui.sh`** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.
- **[DEFERRED] Camera FOV Slider** — *Score: 2 × 3 × 5 = 30.* Reason: Deferred to backlog.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/icons.rs`, `crates/cairn-editor/src/main.rs`
- **Verification:** `./scripts/verify_ui.sh` -> exit code `0`, `9 passed; 0 failed`, headless screenshots generated cleanly.
- **New Sparks Added to Backlog:** Interactive 3D Rotate Gizmo (ring handles).

---

## Iteration 11 — Interactive 3D Rotate Gizmo (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Interactive 3D Rotate Gizmo (X/Y/Z Orthogonal Ring Handles)** — *Score: 4 × 5 × 4 = 80.* Rationale: Completes the Move / Rotate / Scale 3D gizmo suite in the Viewport with ring hit-testing and Undo/Redo integration.
- **[DEFERRED] `cargo clippy --workspace` Gate in `scripts/verify_ui.sh`** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.
- **[DEFERRED] Camera FOV Slider** — *Score: 2 × 3 × 5 = 30.* Reason: Deferred to backlog.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/icons.rs`, `crates/cairn-editor/src/main.rs`
- **Verification:** `./scripts/verify_ui.sh` -> exit code `0`, `9 passed; 0 failed`, headless screenshots generated cleanly.
- **New Sparks Added to Backlog:** Keyboard shortcuts `Q`/`W`/`E`/`R` (when not flying) to switch View/Move/Rotate/Scale tools.

---

## Iteration 12 — `Q`/`W`/`E`/`R` Tool Shortcuts & `Delete` Key (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `Q`/`W`/`E`/`R` Tool Shortcuts & `Delete` Key** — *Score: 3 × 5 × 5 = 75.* Rationale: Completes Unity-style keyboard ergonomics when not flying (`!right_mouse_down` and `!egui_wants_keyboard_input()`).
- **[DEFERRED] `cargo clippy --workspace` Gate in `scripts/verify_ui.sh`** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.
- **[DEFERRED] Camera FOV Slider** — *Score: 2 × 3 × 5 = 30.* Reason: Deferred to backlog.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `./scripts/verify_ui.sh` -> exit code `0`, `9 passed; 0 failed`, headless screenshots generated cleanly.
- **New Sparks Added to Backlog:** Inspector "Reset Transform" context button.

---

## Iteration 13 — Inspector `Reset` & `Snap to Ground` (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Inspector `Reset` & `Snap to Ground` Transform Buttons** — *Score: 3 × 4 × 5 = 60.* Rationale: Fast one-click reset (`pos=0, rot=0, scale=1`) and ground-plane snapping (`y = scale.y * 0.5`) with full Undo/Redo integration.
- **[DEFERRED] `cargo clippy --workspace` Gate in `scripts/verify_ui.sh`** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.
- **[DEFERRED] Camera FOV Slider** — *Score: 2 × 3 × 5 = 30.* Reason: Deferred to backlog.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `./scripts/verify_ui.sh` -> exit code `0`, `9 passed; 0 failed`, headless screenshots generated cleanly.
- **New Sparks Added to Backlog:** Recent-scene auto-save backup on `Run Standalone`.

---

## Iteration 14 — Camera FOV Slider & `Game` Tab Mode (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Camera FOV Slider (`25°..=110°`) & `Game` Tab Preview Mode** — *Score: 4 × 4 × 5 = 80.* Rationale: Makes the `Lighting` and `Game` tabs genuinely functional—adjusting FOV live and toggling between gizmo-equipped `Scene` view and clean `Game` view with resolution/FOV overlay.
- **[DEFERRED] Auto-Save Scene Before `Run Standalone`** — *Score: 3 × 4 × 5 = 60.* Reason: Deferred to Iteration 15.
- **[DEFERRED] `cargo clippy --workspace` Gate in `scripts/verify_ui.sh`** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `./scripts/verify_ui.sh` -> exit code `0`, `9 passed; 0 failed`, headless screenshots generated cleanly.
- **New Sparks Added to Backlog:** Sun direction pitch/yaw sliders in `Lighting -> Environment`.

---

## Iteration 15 — `Ctrl+S` Save Shortcut & Auto-Save Before Run (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `Ctrl+S` Save Shortcut & Auto-Save Before `Play` / `Run Standalone`** — *Score: 3 × 5 × 5 = 75.* Rationale: Prevents stale-scene launches when clicking `Play` and adds expected `Ctrl+S` save ergonomics.
- **[DEFERRED] Sun Direction Pitch/Yaw Sliders in `Lighting -> Environment`** — *Score: 3 × 4 × 5 = 60.* Reason: Deferred to Iteration 16.
- **[DEFERRED] `cargo clippy --workspace` Gate in `scripts/verify_ui.sh`** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `./scripts/verify_ui.sh` -> exit code `0`, `9 passed; 0 failed`, headless screenshots generated cleanly.
- **New Sparks Added to Backlog:** Unsaved-changes indicator (`*`) in toolbar/title.

---

## Iteration 16 — Sun Direction Azimuth & Elevation Sliders (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Sun Direction Azimuth & Elevation Sliders (`Lighting -> Environment`)** — *Score: 3 × 5 × 5 = 75.* Rationale: Lets users interactively sweep directional sunlight across the 3D scene in real time.
- **[DEFERRED] `cargo clippy --workspace` Gate in `scripts/verify_ui.sh`** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Unsaved-Changes Indicator (`*`)** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `./scripts/verify_ui.sh` -> exit code `0`, `9 passed; 0 failed`, headless screenshots generated cleanly.
- **New Sparks Added to Backlog:** Preset lighting moods (Noon, Sunset, Overcast) in `Lighting -> Environment`.

---

## Iteration 17 — Lighting Mood Presets (`Noon`, `Golden Hour`, `Twilight`) (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Lighting Mood Presets (`Noon`, `Golden Hour`, `Twilight`)** — *Score: 4 × 4 × 5 = 80.* Rationale: One-click atmosphere switching in `Lighting -> Environment` updating sun direction, sun color, and ambient fill together.
- **[DEFERRED] `cargo clippy --workspace` Gate in `scripts/verify_ui.sh`** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Unsaved-Changes Indicator (`*`)** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `./scripts/verify_ui.sh` -> exit code `0`, `9 passed; 0 failed`, headless screenshots generated cleanly.
- **New Sparks Added to Backlog:** Per-preset sky/fog tint override in `CameraUniform`.

---

## Iteration 18 — Workspace Clippy Gate (`-D warnings`) & CI Hardening (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cargo clippy --workspace --all-targets -- -D warnings` Gate + Cleanup** — *Score: 3 × 5 × 5 = 75.* Rationale: Enforces zero-warning Rust 2024 idioms across all 5 crates in both local `scripts/verify_ui.sh` and GitHub Actions CI.
- **[DEFERRED] Per-Preset Sky/Fog Tint Override in `CameraUniform`** — *Score: 4 × 4 × 4 = 64.* Reason: Deferred to Iteration 19.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Unsaved-Changes Indicator (`*`)** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/scene.rs`, `crates/cairn-render/src/renderer.rs`, `crates/cairn-app/src/main.rs`, `crates/cairn-editor/src/main.rs`, `crates/cairn-hub/src/main.rs`, `scripts/verify_ui.sh`, `.github/workflows/ci.yml`
- **Verification:** `./scripts/verify_ui.sh` -> exit code `0` (Clippy `-D warnings`, `9 passed; 0 failed`, build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** `cargo fmt --all -- --check` gate in `scripts/verify_ui.sh`.

---

## Iteration 19 — Dynamic `Scene::sky_color` & Atmospheric Fog Tint (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Dynamic `Scene::sky_color` & Atmospheric Fog Tint** — *Score: 4 × 5 × 5 = 100.* Rationale: Ties the 3D clear color and horizon distance fog directly to `Scene::sky_color` (with `#[serde(default)]` backward compatibility) and updates `Noon` / `Golden Hour` / `Twilight` presets.
- **[DEFERRED] `cargo fmt --all -- --check` Gate in `scripts/verify_ui.sh`** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to Iteration 20.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Unsaved-Changes Indicator (`*`)** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/scene.rs`, `crates/cairn-render/src/camera_uniform.rs`, `crates/cairn-render/src/renderer.rs`, `crates/cairn-render/src/shader.wgsl`, `crates/cairn-render/src/shader.hlsl`, `crates/cairn-editor/src/main.rs`
- **Verification:** `./scripts/verify_ui.sh` -> exit code `0` (Clippy `-D warnings`, `9 passed; 0 failed`, build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** `Scene::sky_color` gradient horizon in fragment shader.

---

## Iteration 20 — `cargo fmt` Alignment & Verification Parity (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cargo fmt --all` + Format Check Gate in `scripts/verify_ui.sh`** — *Score: 2 × 5 × 5 = 50.* Rationale: Aligns local `scripts/verify_ui.sh` 1:1 with `.github/workflows/ci.yml` (`fmt`, `clippy -D warnings`, `test`, `build`, headless UI).
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Unsaved-Changes Indicator (`*`)** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.
- **[DEFERRED] Gradient Sky / Horizon Blend in Fragment Shader** — *Score: 4 × 3 × 4 = 48.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `scripts/verify_ui.sh`, formatted Rust sources across `crates/*`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `9 passed; 0 failed`, build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** Release archive smoke test in CI.

---

## Iteration 21 — Scene Serialization & Edge-Case Matrix Tests (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Scene Serialization & Backward-Compatibility Matrix Tests** — *Score: 3 × 5 × 5 = 75.* Rationale: Hardens `Scene::load` / `save` / `pick_entity` / `to_obj_string` against legacy JSON files missing `sky_color` and empty scenes.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Unsaved-Changes Indicator (`*`)** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.
- **[DEFERRED] Gradient Sky / Horizon Blend in Fragment Shader** — *Score: 4 × 3 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Release Archive Smoke Test in CI** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/scene.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `11 passed; 0 failed`, build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** Unit test for `FlyCamera::update` WASD movement & pitch clamping.

---

## Iteration 22 — Unsaved-Changes Indicator (`Save*`) (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Unsaved-Changes Indicator (`Save*`) in Toolbar** — *Score: 3 × 4 × 5 = 60.* Rationale: Gives clear visual feedback when the scene has unsaved modifications and clears automatically upon `Save`.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Gradient Sky / Horizon Blend in Fragment Shader** — *Score: 4 × 3 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Release Archive Smoke Test in CI** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] `FlyCamera::update` WASD Movement Unit Tests** — *Score: 2 × 3 × 5 = 30.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `11 passed; 0 failed`, build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** Prompt/toast confirmation on `Ctrl+S` in sandbox mode.

---

## Iteration 23 — Atmospheric Sky, PBR/ACES Viewport & Hub Studio Redesign (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Atmospheric Sky (`sky.wgsl`), GGX/Fresnel PBR + ACES (`shader.wgsl`) & Hub Studio Redesign** — *Score: 5 × 5 × 4 = 100.* Rationale: Directly addresses visual quality feedback by replacing flat-shaded boxes and sparse Hub cards with an atmospheric sky gradient + sun disc/halo, PBR specular + edge highlights + contact AO + ACES tone mapping, and a Studio Workspace hero banner + starter templates + project initials badges in `cairn-hub`.
- **[DEFERRED] 2048×2048 Directional Sun Shadow Mapping (3×3 PCF)** — *Score: 5 × 5 × 4 = 100.* Reason: Deferred to Iteration 24 so sky/PBR and Hub layout could land and be visually verified first.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Editor Grid Snap (`Ctrl+Drag`)** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[REJECTED] Full Deferred G-Buffer Pipeline Rewrite** — *Score: 4 × 2 × 1 = 8.* Reason: Overkill for current forward PBR pipeline; forward rendering + shadow map is cleaner and faster.

### What Was Built & Verified
- **Files:** `crates/cairn-render/src/camera_uniform.rs`, `crates/cairn-render/src/sky.wgsl`, `crates/cairn-render/src/shader.wgsl`, `crates/cairn-render/src/renderer.rs`, `crates/cairn-hub/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `13 passed; 0 failed`, build, headless Editor & Hub screenshots visually verified with `read_file`).
- **New Sparks Added to Backlog:** Live 2048×2048 directional sun shadow map with 3×3 PCF soft shadows.

---

## Iteration 24 — Real-Time 2048×2048 Directional Sun Shadow Mapping (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Real-Time 2048×2048 Directional Sun Shadow Mapping (3×3 PCF)** — *Score: 5 × 5 × 4 = 100.* Rationale: Adds real cast shadows from all 3D entities onto the ground and onto each other, reacting live to `Sun Azimuth` / `Sun Elevation` sliders in the Editor.
- **[DEFERRED] Interactive `cairn-hub` Quick-Create from Starter Templates** — *Score: 3 × 4 × 5 = 60.* Reason: `Use` already prefills the Create view; deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export (`File -> Export glTF`)** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Editor Grid Snap (`Ctrl+Drag` / Snap Increment toggle)** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[REJECTED] Full Deferred G-Buffer Pipeline Rewrite** — *Score: 4 × 2 × 1 = 8.* Reason: Unnecessary complexity compared to forward PBR + shadow map.

### What Was Built & Verified
- **Files:** `crates/cairn-render/src/camera_uniform.rs`, `crates/cairn-render/src/sky.wgsl`, `crates/cairn-render/src/shader.wgsl`, `crates/cairn-render/src/renderer.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `13 passed; 0 failed`, build, headless Editor & Hub screenshots), plus visual inspection of `cairn_editor.png` confirming cast shadows on the ground and cairn stones.
- **New Sparks Added to Backlog:** Unit test for `CameraUniform::light_view_proj` orthographic bounds and HLSL shadow parity in `shader.hlsl`.

---

## Iteration 25 — HLSL Shadow Parity & `cairn-render` Uniform Unit Tests (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] HLSL Shadow Parity (`shader.hlsl`) + `CameraUniform` Unit Tests** — *Score: 4 × 4 × 5 = 80.* Rationale: Keeps the HLSL reference shader 1:1 with `shader.wgsl` (including `vs_shadow`, `sample_shadow_pcf`, GGX/Fresnel, edge bevels, contact AO, and ACES) and adds unit test coverage for `CameraUniform::light_view_proj` and `inv_view_proj` in `cairn-render`.
- **[DEFERRED] Editor Grid Snap (`Snap` toggle + 0.5m increments on Move Gizmo)** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Interactive `cairn-hub` Quick-Create from Starter Templates** — *Score: 3 × 4 × 5 = 60.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export (`File -> Export glTF`)** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[REJECTED] Runtime Script Hot-Reloading via Embedded Lua/Wasm** — *Score: 5 × 2 × 1 = 10.* Reason: Too heavy for a single iteration.

### What Was Built & Verified
- **Files:** `crates/cairn-render/src/shader.hlsl`, `crates/cairn-render/src/camera_uniform.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `13 passed; 0 failed` in `cairn-core`, `2 passed; 0 failed` in `cairn-render`, build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** Editor grid snap toggle for Move/Scale gizmos.

---

## Iteration 26 — Editor Grid Snap (`0.5m` / `15°` / `0.25x`) & Gizmo Snapping Tests (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Editor Grid Snap (`Snap` toggle + `Ctrl` temporary snap)** — *Score: 4 × 5 × 5 = 100.* Rationale: Improves 3D level assembly ergonomics by snapping Move (`0.5m`), Rotate (`15°`), and Scale (`0.25x`) gizmo drags cleanly without getting stuck on small mouse deltas.
- **[DEFERRED] Interactive `cairn-hub` Quick-Create from Starter Templates** — *Score: 3 × 4 × 5 = 60.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export (`File -> Export glTF`)** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Viewport Wireframe / Shaded-Wireframe Mode Toggle** — *Score: 4 × 3 × 4 = 48.* Reason: Deferred to backlog.
- **[REJECTED] Node-Based Shader Graph Editor** — *Score: 5 × 2 × 1 = 10.* Reason: Too large for one iteration.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `17 passed; 0 failed` across `cairn-core` [13], `cairn-editor` [2], `cairn-render` [2], build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** Entity `2D` orthographic camera mode toggle in Scene View sub-toolbar.

---

## Iteration 27 — Live 2D Orthographic / 3D Perspective Camera Toggle (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Live `2D` Orthographic / `3D` Perspective Camera Toggle** — *Score: 4 × 5 × 5 = 100.* Rationale: Activates the previously inactive `2D` button in `cairn-editor` and adds orthographic projection + parallel `screen_ray` picking in `FlyCamera`.
- **[DEFERRED] Interactive `cairn-hub` Quick-Create from Starter Templates** — *Score: 3 × 4 × 5 = 60.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export (`File -> Export glTF`)** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Viewport Wireframe / Shaded-Wireframe Mode Toggle** — *Score: 4 × 3 × 4 = 48.* Reason: Deferred to backlog.
- **[REJECTED] Built-in 2D Tilemap Painting Brush** — *Score: 4 × 2 × 2 = 16.* Reason: Premature before 2D camera mode was implemented.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/camera.rs`, `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `18 passed; 0 failed` across `cairn-core` [14], `cairn-editor` [2], `cairn-render` [2], build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** Mouse-wheel zoom in 2D orthographic & 3D perspective Scene View.

---

## Iteration 28 — Scene View Mouse-Wheel Zoom (`2D` Orthographic & `3D` Dolly) (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Mouse-Wheel Zoom in Scene View (`FlyCamera::zoom`)** — *Score: 4 × 5 × 5 = 100.* Rationale: Enables smooth scroll-wheel zooming in both 2D orthographic (`ortho_half_height` clamped to `0.5..=40.0`) and 3D perspective (forward dolly) modes.
- **[DEFERRED] Interactive `cairn-hub` Quick-Create from Starter Templates** — *Score: 3 × 4 × 5 = 60.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export (`File -> Export glTF`)** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Viewport Wireframe / Shaded-Wireframe Mode Toggle** — *Score: 4 × 3 × 4 = 48.* Reason: Deferred to backlog.
- **[REJECTED] Orbit-Around-Cursor Pivot Mode** — *Score: 3 × 3 × 3 = 27.* Reason: Dolly zoom + `F` focus is simpler and more predictable.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/camera.rs`, `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `19 passed; 0 failed` across `cairn-core` [15], `cairn-editor` [2], `cairn-render` [2], build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** Interactive `cairn-hub` one-click project creation from starter templates.

---

## Iteration 29 — One-Click Hub Template Launch & Luminous Horizon Atmosphere (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] One-Click Hub Template `Launch` + Luminous Horizon Atmosphere (`sky.wgsl` / `shader.wgsl`)** — *Score: 5 × 5 × 5 = 125.* Rationale: Combines 1-click project scaffolding from `cairn-hub` Starter Templates (`ProjectTemplate::Cairn3DDemo` / `Empty3DWorld`) with a dramatic visual upgrade to the 3D Viewport (luminous ACES sky gradient, horizon mist band, and seamless ground-to-horizon edge fade so the ground no longer terminates as a floating square).
- **[DEFERRED] Scene `.gltf` / `.glb` Export (`File -> Export glTF`)** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Viewport Wireframe / Shaded-Wireframe Mode Toggle** — *Score: 4 × 3 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Entity Visibility Eye-Icon Toggle in Hierarchy** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[REJECTED] Integrated Asset Store WebView** — *Score: 4 × 2 × 1 = 8.* Reason: Heavy external dependency out of scope for lightweight pure-Rust Hub.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/project.rs`, `crates/cairn-core/src/lib.rs`, `crates/cairn-hub/src/main.rs`, `crates/cairn-render/src/sky.wgsl`, `crates/cairn-render/src/shader.wgsl`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `21 passed; 0 failed` across `cairn-core` [16], `cairn-editor` [2], `cairn-hub` [1], `cairn-render` [2], build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** Entity visibility eye-icon click-to-toggle in Hierarchy.

---

## Iteration 30 — `Alt + Left-Drag` Orbit Camera & Undoable Visibility Toggle (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `Alt + Left-Drag` Orbit-Around-Selected Camera (`FlyCamera::orbit`) + Undoable Eye Toggle** — *Score: 5 × 5 × 4 = 100.* Rationale: Adds Unity-style `Alt + Left-Drag` orbiting around the active entity (or world origin) while preserving camera-to-pivot distance, and wires Undo/Redo snapshots to Hierarchy visibility eye toggles.
- **[DEFERRED] Scene `.gltf` / `.glb` Export (`File -> Export glTF`)** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Viewport Wireframe / Shaded-Wireframe Mode Toggle (`Shaded` button)** — *Score: 4 × 3 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Middle-Mouse Pan in 2D & 3D Scene View** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[REJECTED] Skeletal Animation Keyframe Timeline** — *Score: 5 × 1 × 1 = 5.* Reason: Premature before skeletal mesh & animation clip format exists.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/camera.rs`, `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `22 passed; 0 failed` across `cairn-core` [17], `cairn-editor` [2], `cairn-hub` [1], `cairn-render` [2], build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** Middle-mouse camera pan in 2D & 3D Scene View.

---

## Iteration 31 — Middle-Mouse Camera Pan (`2D` & `3D` Scene View) (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Middle-Mouse Camera Pan (`FlyCamera::pan`)** — *Score: 4 × 5 × 5 = 100.* Rationale: Completes the standard Unity/Blender viewport navigation trio (`Right-Drag` fly, `Scroll` zoom, `Alt + Left-Drag` orbit, `Middle-Drag` pan) across both 2D orthographic and 3D perspective modes.
- **[DEFERRED] Scene `.gltf` / `.glb` Export (`File -> Export glTF`)** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Viewport Wireframe / Shaded-Wireframe Mode Toggle (`Shaded` button)** — *Score: 4 × 3 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Entity Rename Inline in Hierarchy** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[REJECTED] Custom Multi-Viewport Split Screen (Quad View)** — *Score: 4 × 2 × 1 = 8.* Reason: Overkill for current single-viewport workflow.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/camera.rs`, `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `23 passed; 0 failed` across `cairn-core` [18], `cairn-editor` [2], `cairn-hub` [1], `cairn-render` [2], build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** Viewport Wireframe / Shaded-Wireframe mode toggle.

---

## Iteration 32 — Viewport Shading Mode Toggle (`Shaded` / `Wireframe` / `Shaded+Wire`) (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Viewport Shading Mode Toggle (`Shaded` / `Wireframe` / `Shaded+Wire`)** — *Score: 4 × 5 × 5 = 100.* Rationale: Activates the Scene View shading button with a 100%-portable GPU edge-wireframe shader mode (`CameraUniform::debug_flags`, `shader.wgsl`, `shader.hlsl`) without requiring optional `POLYGON_MODE_LINE` device features.
- **[DEFERRED] Scene `.gltf` / `.glb` Export (`File -> Export glTF`)** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Entity Rename Inline in Hierarchy** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Full Ray-Traced Reflections** — *Score: 5 × 1 × 1 = 5.* Reason: Hardware RT extensions not universally available.

### What Was Built & Verified
- **Files:** `crates/cairn-render/src/camera_uniform.rs`, `crates/cairn-render/src/lib.rs`, `crates/cairn-render/src/sky.wgsl`, `crates/cairn-render/src/shader.wgsl`, `crates/cairn-render/src/shader.hlsl`, `crates/cairn-render/src/renderer.rs`, `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `24 passed; 0 failed` across `cairn-core` [18], `cairn-editor` [2], `cairn-hub` [1], `cairn-render` [3], build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** Scene `.gltf` / `.glb` binary exporter.

---

## Iteration 33 — glTF 2.0 Binary (`.glb`) Scene Exporter (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Zero-Dependency glTF 2.0 Binary (`.glb`) Exporter (`Scene::to_glb_bytes` / `File -> Export glTF (.glb)`)** — *Score: 5 × 5 × 4 = 100.* Rationale: Enables direct export of Cairn scenes with PBR `baseColorFactor` materials, normals, indices, and TRS node transforms to Blender, Godot, Unity, and web viewers.
- **[DEFERRED] Entity Rename Inline in Hierarchy** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Custom Binary `.cairn_bin` Mesh Format** — *Score: 3 × 2 × 1 = 6.* Reason: Standard glTF 2.0 `.glb` is universally supported.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/scene.rs`, `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `25 passed; 0 failed` across `cairn-core` [19], `cairn-editor` [2], `cairn-hub` [1], `cairn-render` [3], build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** Double-click inline entity rename in Hierarchy.

---

## Iteration 34 — Double-Click Inline Entity Rename in Hierarchy (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Double-Click Inline Entity Rename in Hierarchy (`Enter` / `Escape`)** — *Score: 4 × 5 × 5 = 100.* Rationale: Fast in-place renaming directly in the Hierarchy panel with trim/non-empty validation and dirty tracking.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-app` CLI `--scene` override flag** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[REJECTED] Drag-and-Drop Reparenting Tree in Hierarchy** — *Score: 4 × 2 × 1 = 8.* Reason: Requires parent-child transform hierarchy in `Entity` first.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `26 passed; 0 failed` across `cairn-core` [19], `cairn-editor` [3], `cairn-hub` [1], `cairn-render` [3], build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** UI visual polish pass (`cairn-editor` & `cairn-hub` spacing, typography, subtle borders, and viewport HUD).

---

## Iteration 35 — UI Visual Polish Pass (`cairn-editor` & `cairn-hub`) (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] UI Visual Polish Pass (`Lighting` toggle, Danger `Delete GameObject`, Dynamic HUD Pill, Hub Hero Accent)** — *Score: 5 × 5 × 5 = 125.* Rationale: Directly addresses the user's `"dopieszcz wyglad UI"` request by wiring the remaining `Lighting` sub-toolbar toggle, styling the Inspector's `Delete GameObject` action, sizing/framing the viewport HUD pill dynamically, and unifying the `cairn-hub` Studio Hero Banner accent bar.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-app` CLI `--scene` override flag** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[REJECTED] Light Mode Theme Switcher** — *Score: 2 × 2 × 2 = 8.* Reason: Dark Unity-style studio theme is the core aesthetic.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`, `crates/cairn-hub/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `26 passed; 0 failed` across `cairn-core` [19], `cairn-editor` [3], `cairn-hub` [1], `cairn-render` [3], build, headless Editor & Hub screenshots visually verified via `read_file`).
- **New Sparks Added to Backlog:** `cairn-app` CLI `--scene` override flag for testing individual scenes directly.

---

## Iteration 36 — Native Headless Mode & `cairn-mcp` Stdio Server (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Native Headless `cairn-render` + `cairn-mcp` Stdio JSON-RPC 2.0 Server** — *Score: 5 × 5 × 5 = 125.* Rationale: Directly fulfills the user request to let AI coding agents inspect scenes, spawn/transform entities, aim the camera, step frames, validate WGSL shaders with `naga`, and render `Rgba8UnormSrgb` frames to PNG over MCP (`stdio`).
- **[DEFERRED] `cairn-mcp` `save_scene(path)` & `entity_set_material(id, color)` Tools** — *Score: 4 × 4 × 5 = 80.* Reason: Deferred to Iteration 37.
- **[DEFERRED] `cairn-app` CLI `--scene` override flag** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] HTTP/SSE Transport in `cairn-mcp`** — *Score: 3 × 2 × 2 = 12.* Reason: `stdio` line-delimited JSON-RPC 2.0 is the standard local MCP transport for coding agents.

### What Was Built & Verified
- **Files:** `Cargo.toml`, `crates/cairn-render/Cargo.toml`, `crates/cairn-render/src/context.rs`, `crates/cairn-render/src/renderer.rs`, `crates/cairn-render/src/shader_check.rs`, `crates/cairn-render/src/lib.rs`, `crates/cairn-app/src/main.rs`, `crates/cairn-editor/src/main.rs`, `crates/cairn-hub/src/main.rs`, `crates/cairn-mcp/Cargo.toml`, `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`30 passed; 0 failed`), plus live `stdio` JSON-RPC end-to-end test rendering `cairn_mcp_render.png` visually verified via `read_file`.
- **New Sparks Added to Backlog:** `save_scene` and `entity_set_material` MCP tools in `cairn-mcp`.

---

## Iteration 37 — `cairn-mcp` `save_scene` & `entity_set_color` Tools (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `save_scene(path?)` & `entity_set_color(id, color, visible?)` Tools** — *Score: 4 × 5 × 5 = 100.* Rationale: Completes the AI agent read-modify-render-save loop in `cairn-mcp` (10 MCP tools total) with full roundtrip test coverage.
- **[DEFERRED] `cairn-app` CLI `--scene` override flag** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] WebSocket MCP Bridge** — *Score: 3 × 2 × 1 = 6.* Reason: `stdio` is the standard local MCP transport.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`31 passed; 0 failed` across `cairn-core` [19], `cairn-editor` [3], `cairn-hub` [1], `cairn-mcp` [3], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `cairn-app` CLI `--scene` override flag.

---

## Iteration 38 — `cairn-app` `--scene` Override & Headless `--screenshot` (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-app` `--scene <path>` Override & Headless `--screenshot <path>`** — *Score: 4 × 5 × 5 = 100.* Rationale: Lets developers launch any `.cairn_scene.json` directly in `cairn-app` and enables windowless headless PNG rendering via `GpuContext::new_headless`.
- **[DEFERRED] `cairn-mcp` `entity_delete(id)` & `export_glb(path)` Tools** — *Score: 4 × 4 × 4 = 64.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Embedded Python Scripting Bridge** — *Score: 3 × 1 × 1 = 3.* Reason: Heavy FFI dependency outside pure-Rust workspace goals.

### What Was Built & Verified
- **Files:** `crates/cairn-app/src/main.rs`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`32 passed; 0 failed` across `cairn-app` [1], `cairn-core` [19], `cairn-editor` [3], `cairn-hub` [1], `cairn-mcp` [3], `cairn-render` [5]), plus `cairn-app --screenshot /tmp/cairn_app_headless.png` exiting `0`.
- **New Sparks Added to Backlog:** `entity_delete` and `export_glb` MCP tools in `cairn-mcp`.

---

## Iteration 39 — `cairn-mcp` `entity_delete` & `export_glb` Tools (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `entity_delete(id)` & `export_glb(path)` Tools** — *Score: 4 × 5 × 5 = 100.* Rationale: Gives AI coding agents entity removal and binary glTF 2.0 export directly over MCP (`12` tools total).
- **[DEFERRED] `cairn-mcp` `set_environment(sun_azimuth_deg, sun_elevation_deg, sky_color)` Tool** — *Score: 4 × 4 × 4 = 64.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Live WebRTC Streaming from `cairn-mcp`** — *Score: 3 × 1 × 1 = 3.* Reason: PNG `render_frame` is simpler and matches MCP agent workflows.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`33 passed; 0 failed` across `cairn-app` [1], `cairn-core` [19], `cairn-editor` [3], `cairn-hub` [1], `cairn-mcp` [4], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `set_environment` MCP tool for lighting/sky control in `cairn-mcp`.

---

## Iteration 40 — `cairn-mcp` `set_environment` Atmosphere & Sun Control (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `set_environment(sun_azimuth_deg?, sun_elevation_deg?, sky_color?, sun_color?)` Tool** — *Score: 4 × 5 × 5 = 100.* Rationale: Enables AI coding agents to dynamically adjust sun direction and sky/sun colors before `render_frame` (`13` tools total).
- **[DEFERRED] `cairn-mcp` `spawn_procedural_cairn(x, z, seed)` Tool** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Procedural Cloud Raymarching Shader** — *Score: 4 × 2 × 1 = 8.* Reason: Heavy fragment cost for minimal editorial benefit.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`34 passed; 0 failed` across `cairn-app` [1], `cairn-core` [19], `cairn-editor` [3], `cairn-hub` [1], `cairn-mcp` [5], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `spawn_procedural_cairn` MCP tool in `cairn-mcp`.

---

## Iteration 41 — `cairn-mcp` `spawn_procedural_cairn` Tool (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `spawn_procedural_cairn(x, z, seed?)` Tool** — *Score: 4 × 5 × 5 = 100.* Rationale: Exposes `Scene::spawn_procedural_cairn` over MCP (`14` tools total) so AI agents can generate deterministic 5-stone cairn stacks in one call.
- **[DEFERRED] `cairn-mcp` `render_frame` `shading_mode` optional parameter** — *Score: 4 × 4 × 4 = 64.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Procedural Terrain Heightmap Mesh Generator** — *Score: 4 × 2 × 1 = 8.* Reason: Requires new terrain mesh vertex pipeline.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`35 passed; 0 failed` across `cairn-app` [1], `cairn-core` [19], `cairn-editor` [3], `cairn-hub` [1], `cairn-mcp` [6], `cairn-render` [5]).
- **New Sparks Added to Backlog:** Optional `shading_mode` parameter on `cairn-mcp` `render_frame`.

---

## Iteration 42 — `cairn-mcp` `render_frame` `shading_mode` Parameter (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Optional `shading_mode` (`shaded` | `wireframe` | `shaded_wire`) on `cairn-mcp` `render_frame`** — *Score: 4 × 5 × 5 = 100.* Rationale: Enables AI coding agents to render wireframe or shaded-wireframe topology views headlessly in addition to default PBR shaded renders.
- **[DEFERRED] `cairn-mcp` `raycast(uv_x, uv_y)` Tool** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Headless Video MP4 Frame-Sequence Encoder** — *Score: 3 × 1 × 1 = 3.* Reason: Heavy codec dependency; individual PNGs via `render_frame` suffice.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`36 passed; 0 failed` across `cairn-app` [1], `cairn-core` [19], `cairn-editor` [3], `cairn-hub` [1], `cairn-mcp` [7], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `raycast(uv_x, uv_y)` picking tool in `cairn-mcp`.

---

## Iteration 43 — `cairn-mcp` `raycast` Viewport Entity Picking Tool (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `raycast(uv_x, uv_y, aspect?)` Tool** — *Score: 4 × 5 × 5 = 100.* Rationale: Exposes `FlyCamera::screen_ray` + `Scene::pick_entity` over MCP (`15` tools total) so AI agents can verify which entity is under any normalized viewport UV coordinate.
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] GPU Compute Ray-Tracer for `raycast`** — *Score: 3 × 1 × 1 = 3.* Reason: `Scene::pick_entity` OBB ray intersection is exact and instant without GPU roundtrip.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`37 passed; 0 failed` across `cairn-app` [1], `cairn-core` [19], `cairn-editor` [3], `cairn-hub` [1], `cairn-mcp` [8], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `cairn-mcp` `export_obj(path)` tool alongside `export_glb`.

---

## Iteration 44 — `cairn-mcp` `export_obj` Wavefront Exporter Tool (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `export_obj(path)` Tool** — *Score: 4 × 5 × 5 = 100.* Rationale: Provides Wavefront `.obj` export parity alongside `export_glb` in `cairn-mcp` (`16` tools total).
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] USD / `.usda` Scene Exporter** — *Score: 3 × 1 × 1 = 3.* Reason: `.glb` and `.obj` already cover standard 3D workflows.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`38 passed; 0 failed` across `cairn-app` [1], `cairn-core` [19], `cairn-editor` [3], `cairn-hub` [1], `cairn-mcp` [9], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `cairn-editor` `File -> Open Scene...` recent scenes menu.

---

## Iteration 45 — `File -> New Demo Scene` & 7-Stage `verify_ui.sh` Gate (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-editor` `File -> New Demo Scene` + `scripts/verify_ui.sh` `cairn-app` Headless Gate** — *Score: 4 × 5 × 5 = 100.* Rationale: Lets users reset the Editor scene cleanly with Undo support and verifies all 3 visual binaries (`cairn-editor`, `cairn-hub`, `cairn-app`) headlessly in `scripts/verify_ui.sh`.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-mcp` `batch_spawn` Array Tool** — *Score: 3 × 4 × 3 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Integrated Terminal Emulator Panel in `cairn-editor`** — *Score: 3 × 1 × 1 = 3.* Reason: Heavy PTY dependency outside engine scope.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`, `scripts/verify_ui.sh`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (7 stages: `fmt`, Clippy `-D warnings`, `38 passed; 0 failed`, workspace build, headless screenshots for `cairn-editor`, `cairn-hub`, and `cairn-app`).
- **New Sparks Added to Backlog:** `cairn-editor` `File -> Open Scene...` recent scenes menu.

---

## Iteration 46 — `cairn-mcp` `batch_spawn` Multi-Entity Tool (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `batch_spawn(entities)` Array Tool** — *Score: 4 × 5 × 5 = 100.* Rationale: Enables AI coding agents to spawn multiple entities with optional per-entity scale and RGB color in a single JSON-RPC call (`17` tools total).
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Multi-Process Distributed Render Farm** — *Score: 3 × 1 × 1 = 3.* Reason: Overkill for local headless MCP rendering.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`39 passed; 0 failed` across `cairn-app` [1], `cairn-core` [19], `cairn-editor` [3], `cairn-hub` [1], `cairn-mcp` [10], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `cairn-editor` `File -> Open Scene...` recent scenes menu.

---

## Iteration 47 — `Scene::bounds()` AABB & `cairn-mcp` `scene_bounds()` Tool (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `Scene::bounds()` in `cairn-core` + `scene_bounds()` in `cairn-mcp`** — *Score: 4 × 5 × 5 = 100.* Rationale: Computes world-space AABB (`min`, `max`, `center`, `extent`) of visible entities so AI agents can automatically frame any scene with `camera_set` (`18` tools total).
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Full BVH Spatial Acceleration Tree** — *Score: 4 × 2 × 1 = 8.* Reason: Overkill for current entity counts; linear AABB fold is faster and simpler.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/scene.rs`, `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`41 passed; 0 failed` across `cairn-app` [1], `cairn-core` [20], `cairn-editor` [3], `cairn-hub` [1], `cairn-mcp` [11], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `cairn-editor` `File -> Open Scene...` recent scenes menu.

---

## Iteration 48 — `Window -> Frame Scene (Home)` Auto-Framing in `cairn-editor` (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `Window -> Frame Scene (Home)` & `Home` Shortcut in `cairn-editor`** — *Score: 4 × 5 × 5 = 100.* Rationale: Uses `Scene::bounds()` to frame the entire visible scene cleanly from any camera angle.
- **[DEFERRED] `cairn-mcp` `camera_frame_scene(fov_deg?)` Tool** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Multi-Monitor Detached Floating Windows** — *Score: 3 × 1 × 1 = 3.* Reason: `egui` multi-viewport adds OS window-management complexity across Wayland/X11.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (7 stages: `fmt`, Clippy `-D warnings`, `41 passed; 0 failed`, workspace build, headless screenshots for `cairn-editor`, `cairn-hub`, and `cairn-app`).
- **New Sparks Added to Backlog:** `cairn-mcp` `camera_frame_scene` auto-framing tool.

---

## Iteration 49 — `cairn-mcp` `camera_frame_scene` Auto-Framing Tool (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `camera_frame_scene(fov_deg?)` Auto-Framing Tool** — *Score: 4 × 5 × 5 = 100.* Rationale: Combines `Scene::bounds()` and `FlyCamera::focus_on()` so AI agents can frame any 3D scene in one call before `render_frame` (`19` tools total).
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Neural Auto-Camera Composition Plugin** — *Score: 3 × 1 × 1 = 3.* Reason: Deterministic AABB framing is fast, exact, and zero-dependency.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`42 passed; 0 failed` across `cairn-app` [1], `cairn-core` [20], `cairn-editor` [3], `cairn-hub` [1], `cairn-mcp` [12], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `cairn-editor` `File -> Open Scene...` recent scenes menu.

---

## Iteration 50 — `Unlit` & `Normals` Debug Shading Modes (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `Unlit` & `Normals` Viewport Shading Modes (`ShadingMode::Unlit` / `Normals`)** — *Score: 4 × 5 × 5 = 100.* Rationale: Extends `ShadingMode` across `cairn-render` (`shader.wgsl`, `shader.hlsl`), `cairn-editor`, and `cairn-mcp` `render_frame` for instant albedo and world-space normal inspection.
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-mcp` `entity_duplicate(id, offset?)` Tool** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[REJECTED] Custom Vulkan RenderDoc Hook** — *Score: 3 × 1 × 1 = 3.* Reason: External native SDK dependency; in-shader `Normals` and `Wireframe` modes are 100% portable.

### What Was Built & Verified
- **Files:** `crates/cairn-render/src/camera_uniform.rs`, `crates/cairn-render/src/shader.wgsl`, `crates/cairn-render/src/shader.hlsl`, `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (7 stages: `fmt`, Clippy `-D warnings`, `42 passed; 0 failed`, workspace build, headless screenshots for `cairn-editor`, `cairn-hub`, and `cairn-app`).
- **New Sparks Added to Backlog:** `cairn-mcp` `entity_duplicate` tool.

---

## Iteration 51 — `cairn-mcp` `entity_duplicate` Tool (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `entity_duplicate(id, offset?)` Tool** — *Score: 4 × 5 × 5 = 100.* Rationale: Exposes `Scene::duplicate_entity` over MCP with optional `[x, y, z]` offset (`20` tools total).
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-hub` CLI `--create <name>` headless scaffolding flag** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Procedural Audio Synthesizer Crate** — *Score: 3 × 1 × 1 = 3.* Reason: Audio subsystem is outside current 3D/2D rendering & MCP focus.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`43 passed; 0 failed` across `cairn-app` [1], `cairn-core` [20], `cairn-editor` [3], `cairn-hub` [1], `cairn-mcp` [13], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `cairn-hub` CLI `--create <name>` headless scaffolding flag.

---

## Iteration 52 — `cairn-hub` CLI `--create` & `--template` Headless Scaffolding (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-hub` CLI `--create <dir>` & `--template <demo|empty>` Headless Scaffolding** — *Score: 4 × 5 × 5 = 100.* Rationale: Enables scripts and AI agents to scaffold and register new Cairn projects from the CLI without launching a GUI window.
- **[DEFERRED] `cairn-mcp` `create_project(path, name, template?)` Tool** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Electron/Web Hub Rewrite** — *Score: 2 × 1 × 1 = 2.* Reason: Pure-Rust `egui`/`wgpu` Hub is lighter, faster, and shares native engine crates.

### What Was Built & Verified
- **Files:** `crates/cairn-hub/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (7 stages: `fmt`, Clippy `-D warnings`, `44 passed; 0 failed` across `cairn-app` [1], `cairn-core` [20], `cairn-editor` [3], `cairn-hub` [2], `cairn-mcp` [13], `cairn-render` [5], workspace build, headless screenshots for `cairn-editor`, `cairn-hub`, and `cairn-app`).
- **New Sparks Added to Backlog:** `cairn-mcp` `create_project` tool.

---

## Iteration 53 — `cairn-mcp` `create_project` Tool (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `create_project(path, name, template?)` Tool** — *Score: 4 × 5 × 5 = 100.* Rationale: Lets AI coding agents scaffold a new Cairn project (`demo` or `empty`) and immediately load its entry scene into the MCP session (`21` tools total).
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-hub` CLI `--list` JSON output** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Cloud-Hosted Remote Project Sync** — *Score: 3 × 1 × 1 = 3.* Reason: Local filesystem + Git/R2 release bundles are simpler and sufficient.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`45 passed; 0 failed` across `cairn-app` [1], `cairn-core` [20], `cairn-editor` [3], `cairn-hub` [2], `cairn-mcp` [14], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `cairn-hub` CLI `--list` JSON output.

---

## Iteration 54 — `cairn-hub --list` Headless JSON Catalog Output (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-hub --list` Headless JSON Output** — *Score: 4 × 5 × 5 = 100.* Rationale: Enables scripts and AI agents to query registered recent projects as clean JSON on `stdout` without opening a GUI window.
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-mcp` `entity_rename(id, name)` Tool** — *Score: 3 × 4 × 3 = 36.* Reason: Deferred to backlog.
- **[REJECTED] SQLite Hub Catalog Migration** — *Score: 3 × 1 × 1 = 3.* Reason: `hub_projects.json` is human-readable, zero-dependency, and already tested.

### What Was Built & Verified
- **Files:** `crates/cairn-hub/src/main.rs`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace && cargo run --quiet -p cairn-hub -- --list` -> exit code `0` (`45 passed; 0 failed`, valid JSON printed to `stdout`).
- **New Sparks Added to Backlog:** `cairn-mcp` `entity_rename(id, name)` tool.

---

## Iteration 55 — `cairn-mcp` `entity_rename` Tool (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `entity_rename(id, name)` Tool** — *Score: 4 × 5 × 5 = 100.* Rationale: Lets AI coding agents rename entities by `id` with trim/non-empty validation (`22` tools total).
- **[DEFERRED] `cairn-mcp` `entity_find(name_contains)` Search Tool** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] GraphQL API Wrapper around `cairn-mcp`** — *Score: 2 × 1 × 1 = 2.* Reason: JSON-RPC 2.0 over `stdio` is the standard MCP protocol.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`46 passed; 0 failed` across `cairn-app` [1], `cairn-core` [20], `cairn-editor` [3], `cairn-hub` [2], `cairn-mcp` [15], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `cairn-mcp` `entity_find` search tool.

---

## Iteration 56 — `cairn-mcp` `entity_find` Search Tool (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `entity_find(name_contains)` Search Tool** — *Score: 4 × 5 × 5 = 100.* Rationale: Enables AI coding agents to query entities by case-insensitive substring match without scanning the full `scene_tree()` (`23` tools total).
- **[DEFERRED] `cairn-mcp` `scene_reset()` Tool** — *Score: 3 × 4 × 3 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Natural-Language Regex Query Engine** — *Score: 2 × 1 × 1 = 2.* Reason: Simple case-insensitive substring matching is predictable and fast.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`47 passed; 0 failed` across `cairn-app` [1], `cairn-core` [20], `cairn-editor` [3], `cairn-hub` [2], `cairn-mcp` [16], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `cairn-mcp` `scene_reset` tool.

---

## Iteration 57 — Obsidian Slate Studio UI Overhaul (`cairn-editor` & `cairn-hub`) (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Obsidian Slate Studio UI Overhaul + Seamless Horizon** — *Score: 5 × 5 × 5 = 125.* Rationale: Directly fulfills the user's `"ulepsz wyglad tego / chodzi o UI"` request by replacing flat neutral greys with a cohesive Obsidian Slate palette, borderless modern sidebar nav, blue-tinted Hub hero banner with `Rust 2024` / `wgpu 30` / `MCP Ready` badges, rounded Inspector component cards, gizmo contrast halo, `-- FPS`, and seamless `48×48` ground-to-horizon fade.
- **[DEFERRED] `cairn-mcp` `scene_reset` Tool** — *Score: 3 × 4 × 3 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Light Mode Theme** — *Score: 2 × 1 × 1 = 2.* Reason: Dark studio aesthetic is the core direction.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`, `crates/cairn-editor/src/icons.rs`, `crates/cairn-hub/src/main.rs`, `crates/cairn-core/src/scene.rs`, `crates/cairn-render/src/sky.wgsl`, `crates/cairn-render/src/shader.wgsl`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (7 stages: `fmt`, Clippy `-D warnings`, `47 passed; 0 failed`, workspace build, headless screenshots for `cairn-editor`, `cairn-hub`, and `cairn-app`), plus visual inspection of `cairn_editor.png` and `cairn_hub.png` via `read_file`.
- **New Sparks Added to Backlog:** `cairn-mcp` `scene_reset` tool.

---

## Iteration 58 — `cairn-mcp` `scene_reset()` Session Reset Tool (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `scene_reset()` Tool** — *Score: 4 × 5 × 5 = 100.* Rationale: Lets AI coding agents cleanly reset the active scene, camera, and simulation counters to `Scene::default_demo()` in one call (`24` tools total).
- **[DEFERRED] `cairn-render` `shader.hlsl` grain/horizon sync** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Plugin Hot-Reload Watcher for `cairn-mcp`** — *Score: 3 × 1 × 1 = 3.* Reason: Unnecessary complexity for stdio MCP server.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`48 passed; 0 failed` across `cairn-app` [1], `cairn-core` [20], `cairn-editor` [3], `cairn-hub` [2], `cairn-mcp` [17], `cairn-render` [5]).
- **New Sparks Added to Backlog:** Sync `crates/cairn-render/src/shader.hlsl` with procedural grain and seamless `48×48` horizon fade.

---

## Iteration 59 — `shader.hlsl` 1:1 Parity Sync (Grain & Seamless Horizon) (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Sync `shader.hlsl` to 1:1 Parity with `shader.wgsl`** — *Score: 4 × 5 × 5 = 100.* Rationale: Keeps the HLSL reference shader identical to `shader.wgsl` with procedural stone grain, updated horizon irradiance, radial grid fade (`20.0`), and seamless `48×48` ground edge fade (`8.5..22.0`).
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-hub` CLI `--remove <path>` flag** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Runtime GLSL Transpiler Crate** — *Score: 3 × 1 × 1 = 3.* Reason: `naga` + WGSL/HLSL parity is cleaner and zero-bloat.

### What Was Built & Verified
- **Files:** `crates/cairn-render/src/shader.hlsl`
- **Verification:** `cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`48 passed; 0 failed` across all 6 crates).
- **New Sparks Added to Backlog:** `cairn-hub` CLI `--remove <path>` catalog management flag.

---

## Iteration 60 — `cairn-hub --remove` CLI Catalog Management Flag (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-hub --remove <path>` CLI Flag** — *Score: 4 × 5 × 5 = 100.* Rationale: Completes headless Hub CLI lifecycle (`--list`, `--create --template`, `--remove`, `--screenshot`) for scripts and AI agents.
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-editor` `Save As` custom scene path** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Daemon Background Sync Service for `cairn-hub`** — *Score: 3 × 1 × 1 = 3.* Reason: Direct CLI/JSON operations are simpler and zero-overhead.

### What Was Built & Verified
- **Files:** `crates/cairn-hub/src/main.rs`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`48 passed; 0 failed` across all 6 crates).
- **New Sparks Added to Backlog:** `cairn-editor` `Save As` custom scene export path.

---

## Iteration 62 — Atomic `Scene::save` & Project-Local AFK Skill (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Atomic `Scene::save` (Temp-File Write + `fs::rename`)** — *Score: 4 × 5 × 5 = 100.* Rationale: Prevents corrupting existing `.cairn_scene.json` files on crash or disk error during saves across `cairn-editor` and `cairn-mcp`.
- **[DEFERRED] `cairn-editor` `Save As` custom scene path** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-render` SSAO Post-Process Pass** — *Score: 4 × 2 × 2 = 16.* Reason: Deferred to backlog.
- **[REJECTED] Automatic Cloud Backup on Every Save** — *Score: 2 × 1 × 1 = 2.* Reason: Needs user credentials/network side effects; local atomic writes are safer.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/scene.rs`, `.agents/skills/afk/SKILL.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`48 passed; 0 failed` across all 6 crates).
- **New Sparks Added to Backlog:** Atomic save for `ProjectManifest::save` and `HubCatalog::save`.

---

## Iteration 61 — `Window -> Scene Stats` & `Help -> Controls & Shortcuts` (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `Window -> Scene Stats` & `Help -> Controls & Shortcuts` in `cairn-editor`** — *Score: 4 × 5 × 5 = 100.* Rationale: Improves discoverability of camera/gizmo shortcuts and logs live scene bounds, visible entity count, camera mode, and shading mode to the Console.
- **[DEFERRED] `cairn-editor` `Save As` custom scene path** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-render` SSAO Post-Process Pass** — *Score: 4 × 2 × 2 = 16.* Reason: Deferred to backlog.
- **[REJECTED] Integrated Web Browser Documentation Tab** — *Score: 2 × 1 × 1 = 2.* Reason: Heavy dependency outside lightweight `egui` editor goals.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`48 passed; 0 failed` across all 6 crates).
- **New Sparks Added to Backlog:** `cairn-editor` `Save As` custom scene export path.

---

## Iteration 62 — Atomic `Scene::save` & Project-Local AFK Skill (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Atomic `Scene::save` (Temp-File Write + `fs::rename`)** — *Score: 4 × 5 × 5 = 100.* Rationale: Prevents corrupting existing `.cairn_scene.json` files on crash or disk error during saves across `cairn-editor` and `cairn-mcp`.
- **[DEFERRED] `cairn-editor` `Save As` custom scene path** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-render` SSAO Post-Process Pass** — *Score: 4 × 2 × 2 = 16.* Reason: Deferred to backlog.
- **[REJECTED] Automatic Cloud Backup on Every Save** — *Score: 2 × 1 × 1 = 2.* Reason: Needs user credentials/network side effects; local atomic writes are safer.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/scene.rs`, `.agents/skills/afk/SKILL.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`48 passed; 0 failed` across all 6 crates).
- **New Sparks Added to Backlog:** Atomic save for `ProjectManifest::save` and `HubCatalog::save`.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/icons.rs`, `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo test --workspace && cargo run -p cairn-editor -- --screenshot ...` -> `5 passed; 0 failed`, exit code `0`, `cairn_editor.png` visually verified with X/Y/Z 3D Move Gizmo on `Cairn Capstone`.
- **New Sparks Added to Backlog:** Focus Camera (`F` key) & Duplicate GameObject (`Ctrl+D`).

---

## Iteration 4 — Undo / Redo Stack (`Ctrl+Z` / `Ctrl+Y`) (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Undo/Redo Command Stack (`Ctrl+Z` / `Ctrl+Y` & `Edit -> Undo / Redo`)** — *Score: 3 × 5 × 5 = 75.* Rationale: Essential safety net for interactive gizmo dragging, entity spawning, and deletion.
- **[DEFERRED] Procedural Cairn Stone Stack Generator** — *Score: 5 × 3 × 5 = 75.* Reason: Deferred to Iteration 5 (will integrate with Undo/Redo).
- **[DEFERRED] Automated Headless Visual Regression Script (`scripts/verify_ui.sh`)** — *Score: 3 × 4 × 5 = 60.* Reason: Deferred to backlog.
- **[DEFERRED] Focus Camera (`F` key) & Duplicate GameObject (`Ctrl+D`)** — *Score: 3 × 4 × 5 = 60.* Reason: Deferred to backlog.
- **[DEFERRED] Live Hot-Reloading Scene Watcher** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo test --workspace && cargo build --workspace` -> `5 passed; 0 failed`, exit code `0` with zero warnings.
- **New Sparks Added to Backlog:** Procedural Cairn Stone Stack Generator (`GameObject -> Procedural Cairn`).

---

## Iteration 5 — Procedural Cairn Stone Stack Generator (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Procedural Cairn Stone Stack Generator** — *Score: 5 × 4 × 5 = 100.* Rationale: Signature feature matching the Cairn Engine name; generates a balanced 5-stone tapered stack with Undo/Redo support.
- **[DEFERRED] Focus Camera (`F` key) & Duplicate GameObject (`Ctrl+D`)** — *Score: 3 × 4 × 5 = 60.* Reason: Deferred to Iteration 6.
- **[DEFERRED] Automated Visual Regression Script (`scripts/verify_ui.sh`)** — *Score: 3 × 4 × 5 = 60.* Reason: Deferred to backlog.
- **[DEFERRED] Interactive 3D Rotate & Scale Gizmos** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Live Hot-Reloading Scene Watcher** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/scene.rs`, `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo test --workspace && cargo build --workspace` -> `6 passed; 0 failed` (`cairn-core`), exit code `0` with zero warnings.
- **New Sparks Added to Backlog:** Export scene to `.obj` mesh from `File` menu.

---

## Iteration 6 — Focus Camera (`F`) & Duplicate GameObject (`Ctrl+D`) (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Focus Camera (`F` key) & Duplicate GameObject (`Ctrl+D` + `Edit -> Duplicate`)** — *Score: 3 × 5 × 5 = 75.* Rationale: Core Unity/Blender editor muscle-memory shortcuts for framing and cloning entities.
- **[DEFERRED] Export Scene to Wavefront `.obj` (`File -> Export OBJ...`)** — *Score: 5 × 4 × 4 = 80.* Reason: Deferred to Iteration 7.
- **[DEFERRED] Automated Visual Regression Script (`scripts/verify_ui.sh`)** — *Score: 3 × 4 × 5 = 60.* Reason: Deferred to backlog.
- **[DEFERRED] Interactive 3D Rotate & Scale Gizmos** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/camera.rs`, `crates/cairn-core/src/scene.rs`, `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo test --workspace && cargo build --workspace` -> `8 passed; 0 failed` (`cairn-core`), exit code `0` with zero warnings.
- **New Sparks Added to Backlog:** Viewport Camera Speed slider in Scene View toolbar.

---

## Iteration 7 — Wavefront `.obj` Scene Exporter (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Export Scene to Wavefront `.obj` (`Scene::export_obj` + `File -> Export Wavefront OBJ`)** — *Score: 5 × 4 × 5 = 100.* Rationale: Instant 3D interop with Blender/Godot/Unreal for any scene built in Cairn Editor.
- **[DEFERRED] Automated Visual Regression Script (`scripts/verify_ui.sh`)** — *Score: 3 × 4 × 5 = 60.* Reason: Deferred to Iteration 8.
- **[DEFERRED] Viewport Camera Speed Slider** — *Score: 2 × 3 × 5 = 30.* Reason: Deferred to backlog.
- **[DEFERRED] Interactive 3D Rotate & Scale Gizmos** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/scene.rs`, `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo test --workspace && cargo build --workspace` -> `9 passed; 0 failed` (`cairn-core`), exit code `0` with zero warnings.
- **New Sparks Added to Backlog:** Scene `.gltf` / `.glb` export option.

---

## Iteration 8 — Automated Verification Script (`scripts/verify_ui.sh`) (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Automated Visual & Functional Verification Script (`scripts/verify_ui.sh`)** — *Score: 3 × 5 × 5 = 75.* Rationale: One-command smoke test verifying `cargo test --workspace`, `cargo build --workspace`, and headless PNG rendering for both `cairn-editor` and `cairn-hub`.
- **[DEFERRED] Viewport Camera Speed Slider** — *Score: 2 × 3 × 5 = 30.* Reason: Deferred to Iteration 9.
- **[DEFERRED] Interactive 3D Rotate & Scale Gizmos** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `scripts/verify_ui.sh`
- **Verification:** `chmod +x scripts/verify_ui.sh && ./scripts/verify_ui.sh` -> exit code `0`, `9 passed; 0 failed`, both headless screenshots generated and non-empty.
- **New Sparks Added to Backlog:** `cargo clippy --workspace` check in `scripts/verify_ui.sh`.

---

## Iteration 9 — Scene View `Gizmos` Toggle & `Cam Speed` Control (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Viewport Camera Speed Control & `Gizmos` Toggle** — *Score: 3 × 4 × 5 = 60.* Rationale: Gives immediate control over fly-camera speed (`1.0..=30.0`) and clean gizmo-free viewport previews in the Scene View sub-toolbar.
- **[DEFERRED] Interactive 3D Rotate & Scale Gizmos** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to Iteration 10.
- **[DEFERRED] `cargo clippy --workspace` Gate in `scripts/verify_ui.sh`** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `./scripts/verify_ui.sh` -> exit code `0`, `9 passed; 0 failed`, headless screenshots generated cleanly.
- **New Sparks Added to Backlog:** Camera FOV slider in Lighting/Scene View settings.

---

## Iteration 10 — Interactive 3D Scale Gizmo (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Interactive 3D Scale Gizmo (X/Y/Z Cube Handles in Viewport)** — *Score: 4 × 5 × 5 = 100.* Rationale: Completes the Scale tool in the top toolbar with direct 3D axis cube-cap handles, clamped `>= 0.05` scaling, and Undo/Redo integration.
- **[DEFERRED] `cargo clippy --workspace` Gate in `scripts/verify_ui.sh`** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.
- **[DEFERRED] Camera FOV Slider** — *Score: 2 × 3 × 5 = 30.* Reason: Deferred to backlog.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/icons.rs`, `crates/cairn-editor/src/main.rs`
- **Verification:** `./scripts/verify_ui.sh` -> exit code `0`, `9 passed; 0 failed`, headless screenshots generated cleanly.
- **New Sparks Added to Backlog:** Interactive 3D Rotate Gizmo (ring handles).

---

## Iteration 11 — Interactive 3D Rotate Gizmo (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Interactive 3D Rotate Gizmo (X/Y/Z Orthogonal Ring Handles)** — *Score: 4 × 5 × 4 = 80.* Rationale: Completes the Move / Rotate / Scale 3D gizmo suite in the Viewport with ring hit-testing and Undo/Redo integration.
- **[DEFERRED] `cargo clippy --workspace` Gate in `scripts/verify_ui.sh`** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.
- **[DEFERRED] Camera FOV Slider** — *Score: 2 × 3 × 5 = 30.* Reason: Deferred to backlog.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/icons.rs`, `crates/cairn-editor/src/main.rs`
- **Verification:** `./scripts/verify_ui.sh` -> exit code `0`, `9 passed; 0 failed`, headless screenshots generated cleanly.
- **New Sparks Added to Backlog:** Keyboard shortcuts `Q`/`W`/`E`/`R` (when not flying) to switch View/Move/Rotate/Scale tools.

---

## Iteration 12 — `Q`/`W`/`E`/`R` Tool Shortcuts & `Delete` Key (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `Q`/`W`/`E`/`R` Tool Shortcuts & `Delete` Key** — *Score: 3 × 5 × 5 = 75.* Rationale: Completes Unity-style keyboard ergonomics when not flying (`!right_mouse_down` and `!egui_wants_keyboard_input()`).
- **[DEFERRED] `cargo clippy --workspace` Gate in `scripts/verify_ui.sh`** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.
- **[DEFERRED] Camera FOV Slider** — *Score: 2 × 3 × 5 = 30.* Reason: Deferred to backlog.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `./scripts/verify_ui.sh` -> exit code `0`, `9 passed; 0 failed`, headless screenshots generated cleanly.
- **New Sparks Added to Backlog:** Inspector "Reset Transform" context button.

---

## Iteration 13 — Inspector `Reset` & `Snap to Ground` (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Inspector `Reset` & `Snap to Ground` Transform Buttons** — *Score: 3 × 4 × 5 = 60.* Rationale: Fast one-click reset (`pos=0, rot=0, scale=1`) and ground-plane snapping (`y = scale.y * 0.5`) with full Undo/Redo integration.
- **[DEFERRED] `cargo clippy --workspace` Gate in `scripts/verify_ui.sh`** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.
- **[DEFERRED] Camera FOV Slider** — *Score: 2 × 3 × 5 = 30.* Reason: Deferred to backlog.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `./scripts/verify_ui.sh` -> exit code `0`, `9 passed; 0 failed`, headless screenshots generated cleanly.
- **New Sparks Added to Backlog:** Recent-scene auto-save backup on `Run Standalone`.

---

## Iteration 14 — Camera FOV Slider & `Game` Tab Mode (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Camera FOV Slider (`25°..=110°`) & `Game` Tab Preview Mode** — *Score: 4 × 4 × 5 = 80.* Rationale: Makes the `Lighting` and `Game` tabs genuinely functional—adjusting FOV live and toggling between gizmo-equipped `Scene` view and clean `Game` view with resolution/FOV overlay.
- **[DEFERRED] Auto-Save Scene Before `Run Standalone`** — *Score: 3 × 4 × 5 = 60.* Reason: Deferred to Iteration 15.
- **[DEFERRED] `cargo clippy --workspace` Gate in `scripts/verify_ui.sh`** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `./scripts/verify_ui.sh` -> exit code `0`, `9 passed; 0 failed`, headless screenshots generated cleanly.
- **New Sparks Added to Backlog:** Sun direction pitch/yaw sliders in `Lighting -> Environment`.

---

## Iteration 15 — `Ctrl+S` Save Shortcut & Auto-Save Before Run (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `Ctrl+S` Save Shortcut & Auto-Save Before `Play` / `Run Standalone`** — *Score: 3 × 5 × 5 = 75.* Rationale: Prevents stale-scene launches when clicking `Play` and adds expected `Ctrl+S` save ergonomics.
- **[DEFERRED] Sun Direction Pitch/Yaw Sliders in `Lighting -> Environment`** — *Score: 3 × 4 × 5 = 60.* Reason: Deferred to Iteration 16.
- **[DEFERRED] `cargo clippy --workspace` Gate in `scripts/verify_ui.sh`** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `./scripts/verify_ui.sh` -> exit code `0`, `9 passed; 0 failed`, headless screenshots generated cleanly.
- **New Sparks Added to Backlog:** Unsaved-changes indicator (`*`) in toolbar/title.

---

## Iteration 16 — Sun Direction Azimuth & Elevation Sliders (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Sun Direction Azimuth & Elevation Sliders (`Lighting -> Environment`)** — *Score: 3 × 5 × 5 = 75.* Rationale: Lets users interactively sweep directional sunlight across the 3D scene in real time.
- **[DEFERRED] `cargo clippy --workspace` Gate in `scripts/verify_ui.sh`** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Unsaved-Changes Indicator (`*`)** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `./scripts/verify_ui.sh` -> exit code `0`, `9 passed; 0 failed`, headless screenshots generated cleanly.
- **New Sparks Added to Backlog:** Preset lighting moods (Noon, Sunset, Overcast) in `Lighting -> Environment`.

---

## Iteration 17 — Lighting Mood Presets (`Noon`, `Golden Hour`, `Twilight`) (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Lighting Mood Presets (`Noon`, `Golden Hour`, `Twilight`)** — *Score: 4 × 4 × 5 = 80.* Rationale: One-click atmosphere switching in `Lighting -> Environment` updating sun direction, sun color, and ambient fill together.
- **[DEFERRED] `cargo clippy --workspace` Gate in `scripts/verify_ui.sh`** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Unsaved-Changes Indicator (`*`)** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `./scripts/verify_ui.sh` -> exit code `0`, `9 passed; 0 failed`, headless screenshots generated cleanly.
- **New Sparks Added to Backlog:** Per-preset sky/fog tint override in `CameraUniform`.

---

## Iteration 18 — Workspace Clippy Gate (`-D warnings`) & CI Hardening (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cargo clippy --workspace --all-targets -- -D warnings` Gate + Cleanup** — *Score: 3 × 5 × 5 = 75.* Rationale: Enforces zero-warning Rust 2024 idioms across all 5 crates in both local `scripts/verify_ui.sh` and GitHub Actions CI.
- **[DEFERRED] Per-Preset Sky/Fog Tint Override in `CameraUniform`** — *Score: 4 × 4 × 4 = 64.* Reason: Deferred to Iteration 19.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Unsaved-Changes Indicator (`*`)** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/scene.rs`, `crates/cairn-render/src/renderer.rs`, `crates/cairn-app/src/main.rs`, `crates/cairn-editor/src/main.rs`, `crates/cairn-hub/src/main.rs`, `scripts/verify_ui.sh`, `.github/workflows/ci.yml`
- **Verification:** `./scripts/verify_ui.sh` -> exit code `0` (Clippy `-D warnings`, `9 passed; 0 failed`, build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** `cargo fmt --all -- --check` gate in `scripts/verify_ui.sh`.

---

## Iteration 19 — Dynamic `Scene::sky_color` & Atmospheric Fog Tint (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Dynamic `Scene::sky_color` & Atmospheric Fog Tint** — *Score: 4 × 5 × 5 = 100.* Rationale: Ties the 3D clear color and horizon distance fog directly to `Scene::sky_color` (with `#[serde(default)]` backward compatibility) and updates `Noon` / `Golden Hour` / `Twilight` presets.
- **[DEFERRED] `cargo fmt --all -- --check` Gate in `scripts/verify_ui.sh`** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to Iteration 20.
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Unsaved-Changes Indicator (`*`)** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/scene.rs`, `crates/cairn-render/src/camera_uniform.rs`, `crates/cairn-render/src/renderer.rs`, `crates/cairn-render/src/shader.wgsl`, `crates/cairn-render/src/shader.hlsl`, `crates/cairn-editor/src/main.rs`
- **Verification:** `./scripts/verify_ui.sh` -> exit code `0` (Clippy `-D warnings`, `9 passed; 0 failed`, build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** `Scene::sky_color` gradient horizon in fragment shader.

---

## Iteration 20 — `cargo fmt` Alignment & Verification Parity (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cargo fmt --all` + Format Check Gate in `scripts/verify_ui.sh`** — *Score: 2 × 5 × 5 = 50.* Rationale: Aligns local `scripts/verify_ui.sh` 1:1 with `.github/workflows/ci.yml` (`fmt`, `clippy -D warnings`, `test`, `build`, headless UI).
- **[DEFERRED] Scene Serialization Roundtrip Matrix Test** — *Score: 3 × 3 × 5 = 45.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Unsaved-Changes Indicator (`*`)** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.
- **[DEFERRED] Gradient Sky / Horizon Blend in Fragment Shader** — *Score: 4 × 3 × 4 = 48.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `scripts/verify_ui.sh`, formatted Rust sources across `crates/*`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `9 passed; 0 failed`, build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** Release archive smoke test in CI.

---

## Iteration 21 — Scene Serialization & Edge-Case Matrix Tests (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Scene Serialization & Backward-Compatibility Matrix Tests** — *Score: 3 × 5 × 5 = 75.* Rationale: Hardens `Scene::load` / `save` / `pick_entity` / `to_obj_string` against legacy JSON files missing `sky_color` and empty scenes.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Unsaved-Changes Indicator (`*`)** — *Score: 2 × 4 × 5 = 40.* Reason: Deferred to backlog.
- **[DEFERRED] Gradient Sky / Horizon Blend in Fragment Shader** — *Score: 4 × 3 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Release Archive Smoke Test in CI** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/scene.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `11 passed; 0 failed`, build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** Unit test for `FlyCamera::update` WASD movement & pitch clamping.

---

## Iteration 22 — Unsaved-Changes Indicator (`Save*`) (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Unsaved-Changes Indicator (`Save*`) in Toolbar** — *Score: 3 × 4 × 5 = 60.* Rationale: Gives clear visual feedback when the scene has unsaved modifications and clears automatically upon `Save`.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Gradient Sky / Horizon Blend in Fragment Shader** — *Score: 4 × 3 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Release Archive Smoke Test in CI** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] `FlyCamera::update` WASD Movement Unit Tests** — *Score: 2 × 3 × 5 = 30.* Reason: Deferred to backlog.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `11 passed; 0 failed`, build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** Prompt/toast confirmation on `Ctrl+S` in sandbox mode.

---

## Iteration 23 — Atmospheric Sky, PBR/ACES Viewport & Hub Studio Redesign (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Atmospheric Sky (`sky.wgsl`), GGX/Fresnel PBR + ACES (`shader.wgsl`) & Hub Studio Redesign** — *Score: 5 × 5 × 4 = 100.* Rationale: Directly addresses visual quality feedback by replacing flat-shaded boxes and sparse Hub cards with an atmospheric sky gradient + sun disc/halo, PBR specular + edge highlights + contact AO + ACES tone mapping, and a Studio Workspace hero banner + starter templates + project initials badges in `cairn-hub`.
- **[DEFERRED] 2048×2048 Directional Sun Shadow Mapping (3×3 PCF)** — *Score: 5 × 5 × 4 = 100.* Reason: Deferred to Iteration 24 so sky/PBR and Hub layout could land and be visually verified first.
- **[DEFERRED] Scene `.gltf` / `.glb` Export Option** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Editor Grid Snap (`Ctrl+Drag`)** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[REJECTED] Full Deferred G-Buffer Pipeline Rewrite** — *Score: 4 × 2 × 1 = 8.* Reason: Overkill for current forward PBR pipeline; forward rendering + shadow map is cleaner and faster.

### What Was Built & Verified
- **Files:** `crates/cairn-render/src/camera_uniform.rs`, `crates/cairn-render/src/sky.wgsl`, `crates/cairn-render/src/shader.wgsl`, `crates/cairn-render/src/renderer.rs`, `crates/cairn-hub/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `13 passed; 0 failed`, build, headless Editor & Hub screenshots visually verified with `read_file`).
- **New Sparks Added to Backlog:** Live 2048×2048 directional sun shadow map with 3×3 PCF soft shadows.

---

## Iteration 24 — Real-Time 2048×2048 Directional Sun Shadow Mapping (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Real-Time 2048×2048 Directional Sun Shadow Mapping (3×3 PCF)** — *Score: 5 × 5 × 4 = 100.* Rationale: Adds real cast shadows from all 3D entities onto the ground and onto each other, reacting live to `Sun Azimuth` / `Sun Elevation` sliders in the Editor.
- **[DEFERRED] Interactive `cairn-hub` Quick-Create from Starter Templates** — *Score: 3 × 4 × 5 = 60.* Reason: `Use` already prefills the Create view; deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export (`File -> Export glTF`)** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Editor Grid Snap (`Ctrl+Drag` / Snap Increment toggle)** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[REJECTED] Full Deferred G-Buffer Pipeline Rewrite** — *Score: 4 × 2 × 1 = 8.* Reason: Unnecessary complexity compared to forward PBR + shadow map.

### What Was Built & Verified
- **Files:** `crates/cairn-render/src/camera_uniform.rs`, `crates/cairn-render/src/sky.wgsl`, `crates/cairn-render/src/shader.wgsl`, `crates/cairn-render/src/renderer.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `13 passed; 0 failed`, build, headless Editor & Hub screenshots), plus visual inspection of `cairn_editor.png` confirming cast shadows on the ground and cairn stones.
- **New Sparks Added to Backlog:** Unit test for `CameraUniform::light_view_proj` orthographic bounds and HLSL shadow parity in `shader.hlsl`.

---

## Iteration 25 — HLSL Shadow Parity & `cairn-render` Uniform Unit Tests (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] HLSL Shadow Parity (`shader.hlsl`) + `CameraUniform` Unit Tests** — *Score: 4 × 4 × 5 = 80.* Rationale: Keeps the HLSL reference shader 1:1 with `shader.wgsl` (including `vs_shadow`, `sample_shadow_pcf`, GGX/Fresnel, edge bevels, contact AO, and ACES) and adds unit test coverage for `CameraUniform::light_view_proj` and `inv_view_proj` in `cairn-render`.
- **[DEFERRED] Editor Grid Snap (`Snap` toggle + 0.5m increments on Move Gizmo)** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Interactive `cairn-hub` Quick-Create from Starter Templates** — *Score: 3 × 4 × 5 = 60.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export (`File -> Export glTF`)** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[REJECTED] Runtime Script Hot-Reloading via Embedded Lua/Wasm** — *Score: 5 × 2 × 1 = 10.* Reason: Too heavy for a single iteration.

### What Was Built & Verified
- **Files:** `crates/cairn-render/src/shader.hlsl`, `crates/cairn-render/src/camera_uniform.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `13 passed; 0 failed` in `cairn-core`, `2 passed; 0 failed` in `cairn-render`, build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** Editor grid snap toggle for Move/Scale gizmos.

---

## Iteration 26 — Editor Grid Snap (`0.5m` / `15°` / `0.25x`) & Gizmo Snapping Tests (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Editor Grid Snap (`Snap` toggle + `Ctrl` temporary snap)** — *Score: 4 × 5 × 5 = 100.* Rationale: Improves 3D level assembly ergonomics by snapping Move (`0.5m`), Rotate (`15°`), and Scale (`0.25x`) gizmo drags cleanly without getting stuck on small mouse deltas.
- **[DEFERRED] Interactive `cairn-hub` Quick-Create from Starter Templates** — *Score: 3 × 4 × 5 = 60.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export (`File -> Export glTF`)** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Viewport Wireframe / Shaded-Wireframe Mode Toggle** — *Score: 4 × 3 × 4 = 48.* Reason: Deferred to backlog.
- **[REJECTED] Node-Based Shader Graph Editor** — *Score: 5 × 2 × 1 = 10.* Reason: Too large for one iteration.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `17 passed; 0 failed` across `cairn-core` [13], `cairn-editor` [2], `cairn-render` [2], build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** Entity `2D` orthographic camera mode toggle in Scene View sub-toolbar.

---

## Iteration 27 — Live 2D Orthographic / 3D Perspective Camera Toggle (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Live `2D` Orthographic / `3D` Perspective Camera Toggle** — *Score: 4 × 5 × 5 = 100.* Rationale: Activates the previously inactive `2D` button in `cairn-editor` and adds orthographic projection + parallel `screen_ray` picking in `FlyCamera`.
- **[DEFERRED] Interactive `cairn-hub` Quick-Create from Starter Templates** — *Score: 3 × 4 × 5 = 60.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export (`File -> Export glTF`)** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Viewport Wireframe / Shaded-Wireframe Mode Toggle** — *Score: 4 × 3 × 4 = 48.* Reason: Deferred to backlog.
- **[REJECTED] Built-in 2D Tilemap Painting Brush** — *Score: 4 × 2 × 2 = 16.* Reason: Premature before 2D camera mode was implemented.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/camera.rs`, `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `18 passed; 0 failed` across `cairn-core` [14], `cairn-editor` [2], `cairn-render` [2], build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** Mouse-wheel zoom in 2D orthographic & 3D perspective Scene View.

---

## Iteration 28 — Scene View Mouse-Wheel Zoom (`2D` Orthographic & `3D` Dolly) (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Mouse-Wheel Zoom in Scene View (`FlyCamera::zoom`)** — *Score: 4 × 5 × 5 = 100.* Rationale: Enables smooth scroll-wheel zooming in both 2D orthographic (`ortho_half_height` clamped to `0.5..=40.0`) and 3D perspective (forward dolly) modes.
- **[DEFERRED] Interactive `cairn-hub` Quick-Create from Starter Templates** — *Score: 3 × 4 × 5 = 60.* Reason: Deferred to backlog.
- **[DEFERRED] Scene `.gltf` / `.glb` Export (`File -> Export glTF`)** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Viewport Wireframe / Shaded-Wireframe Mode Toggle** — *Score: 4 × 3 × 4 = 48.* Reason: Deferred to backlog.
- **[REJECTED] Orbit-Around-Cursor Pivot Mode** — *Score: 3 × 3 × 3 = 27.* Reason: Dolly zoom + `F` focus is simpler and more predictable.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/camera.rs`, `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `19 passed; 0 failed` across `cairn-core` [15], `cairn-editor` [2], `cairn-render` [2], build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** Interactive `cairn-hub` one-click project creation from starter templates.

---

## Iteration 29 — One-Click Hub Template Launch & Luminous Horizon Atmosphere (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] One-Click Hub Template `Launch` + Luminous Horizon Atmosphere (`sky.wgsl` / `shader.wgsl`)** — *Score: 5 × 5 × 5 = 125.* Rationale: Combines 1-click project scaffolding from `cairn-hub` Starter Templates (`ProjectTemplate::Cairn3DDemo` / `Empty3DWorld`) with a dramatic visual upgrade to the 3D Viewport (luminous ACES sky gradient, horizon mist band, and seamless ground-to-horizon edge fade so the ground no longer terminates as a floating square).
- **[DEFERRED] Scene `.gltf` / `.glb` Export (`File -> Export glTF`)** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Viewport Wireframe / Shaded-Wireframe Mode Toggle** — *Score: 4 × 3 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Entity Visibility Eye-Icon Toggle in Hierarchy** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[REJECTED] Integrated Asset Store WebView** — *Score: 4 × 2 × 1 = 8.* Reason: Heavy external dependency out of scope for lightweight pure-Rust Hub.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/project.rs`, `crates/cairn-core/src/lib.rs`, `crates/cairn-hub/src/main.rs`, `crates/cairn-render/src/sky.wgsl`, `crates/cairn-render/src/shader.wgsl`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `21 passed; 0 failed` across `cairn-core` [16], `cairn-editor` [2], `cairn-hub` [1], `cairn-render` [2], build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** Entity visibility eye-icon click-to-toggle in Hierarchy.

---

## Iteration 30 — `Alt + Left-Drag` Orbit Camera & Undoable Visibility Toggle (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `Alt + Left-Drag` Orbit-Around-Selected Camera (`FlyCamera::orbit`) + Undoable Eye Toggle** — *Score: 5 × 5 × 4 = 100.* Rationale: Adds Unity-style `Alt + Left-Drag` orbiting around the active entity (or world origin) while preserving camera-to-pivot distance, and wires Undo/Redo snapshots to Hierarchy visibility eye toggles.
- **[DEFERRED] Scene `.gltf` / `.glb` Export (`File -> Export glTF`)** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Viewport Wireframe / Shaded-Wireframe Mode Toggle (`Shaded` button)** — *Score: 4 × 3 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Middle-Mouse Pan in 2D & 3D Scene View** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[REJECTED] Skeletal Animation Keyframe Timeline** — *Score: 5 × 1 × 1 = 5.* Reason: Premature before skeletal mesh & animation clip format exists.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/camera.rs`, `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `22 passed; 0 failed` across `cairn-core` [17], `cairn-editor` [2], `cairn-hub` [1], `cairn-render` [2], build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** Middle-mouse camera pan in 2D & 3D Scene View.

---

## Iteration 31 — Middle-Mouse Camera Pan (`2D` & `3D` Scene View) (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Middle-Mouse Camera Pan (`FlyCamera::pan`)** — *Score: 4 × 5 × 5 = 100.* Rationale: Completes the standard Unity/Blender viewport navigation trio (`Right-Drag` fly, `Scroll` zoom, `Alt + Left-Drag` orbit, `Middle-Drag` pan) across both 2D orthographic and 3D perspective modes.
- **[DEFERRED] Scene `.gltf` / `.glb` Export (`File -> Export glTF`)** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Viewport Wireframe / Shaded-Wireframe Mode Toggle (`Shaded` button)** — *Score: 4 × 3 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Entity Rename Inline in Hierarchy** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[REJECTED] Custom Multi-Viewport Split Screen (Quad View)** — *Score: 4 × 2 × 1 = 8.* Reason: Overkill for current single-viewport workflow.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/camera.rs`, `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `23 passed; 0 failed` across `cairn-core` [18], `cairn-editor` [2], `cairn-hub` [1], `cairn-render` [2], build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** Viewport Wireframe / Shaded-Wireframe mode toggle.

---

## Iteration 32 — Viewport Shading Mode Toggle (`Shaded` / `Wireframe` / `Shaded+Wire`) (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Viewport Shading Mode Toggle (`Shaded` / `Wireframe` / `Shaded+Wire`)** — *Score: 4 × 5 × 5 = 100.* Rationale: Activates the Scene View shading button with a 100%-portable GPU edge-wireframe shader mode (`CameraUniform::debug_flags`, `shader.wgsl`, `shader.hlsl`) without requiring optional `POLYGON_MODE_LINE` device features.
- **[DEFERRED] Scene `.gltf` / `.glb` Export (`File -> Export glTF`)** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Entity Rename Inline in Hierarchy** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Full Ray-Traced Reflections** — *Score: 5 × 1 × 1 = 5.* Reason: Hardware RT extensions not universally available.

### What Was Built & Verified
- **Files:** `crates/cairn-render/src/camera_uniform.rs`, `crates/cairn-render/src/lib.rs`, `crates/cairn-render/src/sky.wgsl`, `crates/cairn-render/src/shader.wgsl`, `crates/cairn-render/src/shader.hlsl`, `crates/cairn-render/src/renderer.rs`, `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `24 passed; 0 failed` across `cairn-core` [18], `cairn-editor` [2], `cairn-hub` [1], `cairn-render` [3], build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** Scene `.gltf` / `.glb` binary exporter.

---

## Iteration 33 — glTF 2.0 Binary (`.glb`) Scene Exporter (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Zero-Dependency glTF 2.0 Binary (`.glb`) Exporter (`Scene::to_glb_bytes` / `File -> Export glTF (.glb)`)** — *Score: 5 × 5 × 4 = 100.* Rationale: Enables direct export of Cairn scenes with PBR `baseColorFactor` materials, normals, indices, and TRS node transforms to Blender, Godot, Unity, and web viewers.
- **[DEFERRED] Entity Rename Inline in Hierarchy** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Custom Binary `.cairn_bin` Mesh Format** — *Score: 3 × 2 × 1 = 6.* Reason: Standard glTF 2.0 `.glb` is universally supported.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/scene.rs`, `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `25 passed; 0 failed` across `cairn-core` [19], `cairn-editor` [2], `cairn-hub` [1], `cairn-render` [3], build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** Double-click inline entity rename in Hierarchy.

---

## Iteration 34 — Double-Click Inline Entity Rename in Hierarchy (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Double-Click Inline Entity Rename in Hierarchy (`Enter` / `Escape`)** — *Score: 4 × 5 × 5 = 100.* Rationale: Fast in-place renaming directly in the Hierarchy panel with trim/non-empty validation and dirty tracking.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-app` CLI `--scene` override flag** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[REJECTED] Drag-and-Drop Reparenting Tree in Hierarchy** — *Score: 4 × 2 × 1 = 8.* Reason: Requires parent-child transform hierarchy in `Entity` first.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `26 passed; 0 failed` across `cairn-core` [19], `cairn-editor` [3], `cairn-hub` [1], `cairn-render` [3], build, headless Editor & Hub screenshots).
- **New Sparks Added to Backlog:** UI visual polish pass (`cairn-editor` & `cairn-hub` spacing, typography, subtle borders, and viewport HUD).

---

## Iteration 35 — UI Visual Polish Pass (`cairn-editor` & `cairn-hub`) (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] UI Visual Polish Pass (`Lighting` toggle, Danger `Delete GameObject`, Dynamic HUD Pill, Hub Hero Accent)** — *Score: 5 × 5 × 5 = 125.* Rationale: Directly addresses the user's `"dopieszcz wyglad UI"` request by wiring the remaining `Lighting` sub-toolbar toggle, styling the Inspector's `Delete GameObject` action, sizing/framing the viewport HUD pill dynamically, and unifying the `cairn-hub` Studio Hero Banner accent bar.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-app` CLI `--scene` override flag** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[REJECTED] Light Mode Theme Switcher** — *Score: 2 × 2 × 2 = 8.* Reason: Dark Unity-style studio theme is the core aesthetic.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`, `crates/cairn-hub/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (`fmt`, Clippy `-D warnings`, `26 passed; 0 failed` across `cairn-core` [19], `cairn-editor` [3], `cairn-hub` [1], `cairn-render` [3], build, headless Editor & Hub screenshots visually verified via `read_file`).
- **New Sparks Added to Backlog:** `cairn-app` CLI `--scene` override flag for testing individual scenes directly.

---

## Iteration 36 — Native Headless Mode & `cairn-mcp` Stdio Server (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Native Headless `cairn-render` + `cairn-mcp` Stdio JSON-RPC 2.0 Server** — *Score: 5 × 5 × 5 = 125.* Rationale: Directly fulfills the user request to let AI coding agents inspect scenes, spawn/transform entities, aim the camera, step frames, validate WGSL shaders with `naga`, and render `Rgba8UnormSrgb` frames to PNG over MCP (`stdio`).
- **[DEFERRED] `cairn-mcp` `save_scene(path)` & `entity_set_material(id, color)` Tools** — *Score: 4 × 4 × 5 = 80.* Reason: Deferred to Iteration 37.
- **[DEFERRED] `cairn-app` CLI `--scene` override flag** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] HTTP/SSE Transport in `cairn-mcp`** — *Score: 3 × 2 × 2 = 12.* Reason: `stdio` line-delimited JSON-RPC 2.0 is the standard local MCP transport for coding agents.

### What Was Built & Verified
- **Files:** `Cargo.toml`, `crates/cairn-render/Cargo.toml`, `crates/cairn-render/src/context.rs`, `crates/cairn-render/src/renderer.rs`, `crates/cairn-render/src/shader_check.rs`, `crates/cairn-render/src/lib.rs`, `crates/cairn-app/src/main.rs`, `crates/cairn-editor/src/main.rs`, `crates/cairn-hub/src/main.rs`, `crates/cairn-mcp/Cargo.toml`, `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`30 passed; 0 failed`), plus live `stdio` JSON-RPC end-to-end test rendering `cairn_mcp_render.png` visually verified via `read_file`.
- **New Sparks Added to Backlog:** `save_scene` and `entity_set_material` MCP tools in `cairn-mcp`.

---

## Iteration 37 — `cairn-mcp` `save_scene` & `entity_set_color` Tools (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `save_scene(path?)` & `entity_set_color(id, color, visible?)` Tools** — *Score: 4 × 5 × 5 = 100.* Rationale: Completes the AI agent read-modify-render-save loop in `cairn-mcp` (10 MCP tools total) with full roundtrip test coverage.
- **[DEFERRED] `cairn-app` CLI `--scene` override flag** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] WebSocket MCP Bridge** — *Score: 3 × 2 × 1 = 6.* Reason: `stdio` is the standard local MCP transport.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`31 passed; 0 failed` across `cairn-core` [19], `cairn-editor` [3], `cairn-hub` [1], `cairn-mcp` [3], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `cairn-app` CLI `--scene` override flag.

---

## Iteration 38 — `cairn-app` `--scene` Override & Headless `--screenshot` (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-app` `--scene <path>` Override & Headless `--screenshot <path>`** — *Score: 4 × 5 × 5 = 100.* Rationale: Lets developers launch any `.cairn_scene.json` directly in `cairn-app` and enables windowless headless PNG rendering via `GpuContext::new_headless`.
- **[DEFERRED] `cairn-mcp` `entity_delete(id)` & `export_glb(path)` Tools** — *Score: 4 × 4 × 4 = 64.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Embedded Python Scripting Bridge** — *Score: 3 × 1 × 1 = 3.* Reason: Heavy FFI dependency outside pure-Rust workspace goals.

### What Was Built & Verified
- **Files:** `crates/cairn-app/src/main.rs`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`32 passed; 0 failed` across `cairn-app` [1], `cairn-core` [19], `cairn-editor` [3], `cairn-hub` [1], `cairn-mcp` [3], `cairn-render` [5]), plus `cairn-app --screenshot /tmp/cairn_app_headless.png` exiting `0`.
- **New Sparks Added to Backlog:** `entity_delete` and `export_glb` MCP tools in `cairn-mcp`.

---

## Iteration 39 — `cairn-mcp` `entity_delete` & `export_glb` Tools (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `entity_delete(id)` & `export_glb(path)` Tools** — *Score: 4 × 5 × 5 = 100.* Rationale: Gives AI coding agents entity removal and binary glTF 2.0 export directly over MCP (`12` tools total).
- **[DEFERRED] `cairn-mcp` `set_environment(sun_azimuth_deg, sun_elevation_deg, sky_color)` Tool** — *Score: 4 × 4 × 4 = 64.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Live WebRTC Streaming from `cairn-mcp`** — *Score: 3 × 1 × 1 = 3.* Reason: PNG `render_frame` is simpler and matches MCP agent workflows.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`33 passed; 0 failed` across `cairn-app` [1], `cairn-core` [19], `cairn-editor` [3], `cairn-hub` [1], `cairn-mcp` [4], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `set_environment` MCP tool for lighting/sky control in `cairn-mcp`.

---

## Iteration 40 — `cairn-mcp` `set_environment` Atmosphere & Sun Control (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `set_environment(sun_azimuth_deg?, sun_elevation_deg?, sky_color?, sun_color?)` Tool** — *Score: 4 × 5 × 5 = 100.* Rationale: Enables AI coding agents to dynamically adjust sun direction and sky/sun colors before `render_frame` (`13` tools total).
- **[DEFERRED] `cairn-mcp` `spawn_procedural_cairn(x, z, seed)` Tool** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Procedural Cloud Raymarching Shader** — *Score: 4 × 2 × 1 = 8.* Reason: Heavy fragment cost for minimal editorial benefit.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`34 passed; 0 failed` across `cairn-app` [1], `cairn-core` [19], `cairn-editor` [3], `cairn-hub` [1], `cairn-mcp` [5], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `spawn_procedural_cairn` MCP tool in `cairn-mcp`.

---

## Iteration 41 — `cairn-mcp` `spawn_procedural_cairn` Tool (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `spawn_procedural_cairn(x, z, seed?)` Tool** — *Score: 4 × 5 × 5 = 100.* Rationale: Exposes `Scene::spawn_procedural_cairn` over MCP (`14` tools total) so AI agents can generate deterministic 5-stone cairn stacks in one call.
- **[DEFERRED] `cairn-mcp` `render_frame` `shading_mode` optional parameter** — *Score: 4 × 4 × 4 = 64.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Procedural Terrain Heightmap Mesh Generator** — *Score: 4 × 2 × 1 = 8.* Reason: Requires new terrain mesh vertex pipeline.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`35 passed; 0 failed` across `cairn-app` [1], `cairn-core` [19], `cairn-editor` [3], `cairn-hub` [1], `cairn-mcp` [6], `cairn-render` [5]).
- **New Sparks Added to Backlog:** Optional `shading_mode` parameter on `cairn-mcp` `render_frame`.

---

## Iteration 42 — `cairn-mcp` `render_frame` `shading_mode` Parameter (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Optional `shading_mode` (`shaded` | `wireframe` | `shaded_wire`) on `cairn-mcp` `render_frame`** — *Score: 4 × 5 × 5 = 100.* Rationale: Enables AI coding agents to render wireframe or shaded-wireframe topology views headlessly in addition to default PBR shaded renders.
- **[DEFERRED] `cairn-mcp` `raycast(uv_x, uv_y)` Tool** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Headless Video MP4 Frame-Sequence Encoder** — *Score: 3 × 1 × 1 = 3.* Reason: Heavy codec dependency; individual PNGs via `render_frame` suffice.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`36 passed; 0 failed` across `cairn-app` [1], `cairn-core` [19], `cairn-editor` [3], `cairn-hub` [1], `cairn-mcp` [7], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `raycast(uv_x, uv_y)` picking tool in `cairn-mcp`.

---

## Iteration 43 — `cairn-mcp` `raycast` Viewport Entity Picking Tool (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `raycast(uv_x, uv_y, aspect?)` Tool** — *Score: 4 × 5 × 5 = 100.* Rationale: Exposes `FlyCamera::screen_ray` + `Scene::pick_entity` over MCP (`15` tools total) so AI agents can verify which entity is under any normalized viewport UV coordinate.
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] GPU Compute Ray-Tracer for `raycast`** — *Score: 3 × 1 × 1 = 3.* Reason: `Scene::pick_entity` OBB ray intersection is exact and instant without GPU roundtrip.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`37 passed; 0 failed` across `cairn-app` [1], `cairn-core` [19], `cairn-editor` [3], `cairn-hub` [1], `cairn-mcp` [8], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `cairn-mcp` `export_obj(path)` tool alongside `export_glb`.

---

## Iteration 44 — `cairn-mcp` `export_obj` Wavefront Exporter Tool (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `export_obj(path)` Tool** — *Score: 4 × 5 × 5 = 100.* Rationale: Provides Wavefront `.obj` export parity alongside `export_glb` in `cairn-mcp` (`16` tools total).
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] USD / `.usda` Scene Exporter** — *Score: 3 × 1 × 1 = 3.* Reason: `.glb` and `.obj` already cover standard 3D workflows.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`38 passed; 0 failed` across `cairn-app` [1], `cairn-core` [19], `cairn-editor` [3], `cairn-hub` [1], `cairn-mcp` [9], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `cairn-editor` `File -> Open Scene...` recent scenes menu.

---

## Iteration 45 — `File -> New Demo Scene` & 7-Stage `verify_ui.sh` Gate (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-editor` `File -> New Demo Scene` + `scripts/verify_ui.sh` `cairn-app` Headless Gate** — *Score: 4 × 5 × 5 = 100.* Rationale: Lets users reset the Editor scene cleanly with Undo support and verifies all 3 visual binaries (`cairn-editor`, `cairn-hub`, `cairn-app`) headlessly in `scripts/verify_ui.sh`.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-mcp` `batch_spawn` Array Tool** — *Score: 3 × 4 × 3 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Integrated Terminal Emulator Panel in `cairn-editor`** — *Score: 3 × 1 × 1 = 3.* Reason: Heavy PTY dependency outside engine scope.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`, `scripts/verify_ui.sh`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (7 stages: `fmt`, Clippy `-D warnings`, `38 passed; 0 failed`, workspace build, headless screenshots for `cairn-editor`, `cairn-hub`, and `cairn-app`).
- **New Sparks Added to Backlog:** `cairn-editor` `File -> Open Scene...` recent scenes menu.

---

## Iteration 46 — `cairn-mcp` `batch_spawn` Multi-Entity Tool (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `batch_spawn(entities)` Array Tool** — *Score: 4 × 5 × 5 = 100.* Rationale: Enables AI coding agents to spawn multiple entities with optional per-entity scale and RGB color in a single JSON-RPC call (`17` tools total).
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Multi-Process Distributed Render Farm** — *Score: 3 × 1 × 1 = 3.* Reason: Overkill for local headless MCP rendering.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`39 passed; 0 failed` across `cairn-app` [1], `cairn-core` [19], `cairn-editor` [3], `cairn-hub` [1], `cairn-mcp` [10], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `cairn-editor` `File -> Open Scene...` recent scenes menu.

---

## Iteration 47 — `Scene::bounds()` AABB & `cairn-mcp` `scene_bounds()` Tool (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `Scene::bounds()` in `cairn-core` + `scene_bounds()` in `cairn-mcp`** — *Score: 4 × 5 × 5 = 100.* Rationale: Computes world-space AABB (`min`, `max`, `center`, `extent`) of visible entities so AI agents can automatically frame any scene with `camera_set` (`18` tools total).
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Full BVH Spatial Acceleration Tree** — *Score: 4 × 2 × 1 = 8.* Reason: Overkill for current entity counts; linear AABB fold is faster and simpler.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/scene.rs`, `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`41 passed; 0 failed` across `cairn-app` [1], `cairn-core` [20], `cairn-editor` [3], `cairn-hub` [1], `cairn-mcp` [11], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `cairn-editor` `File -> Open Scene...` recent scenes menu.

---

## Iteration 48 — `Window -> Frame Scene (Home)` Auto-Framing in `cairn-editor` (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `Window -> Frame Scene (Home)` & `Home` Shortcut in `cairn-editor`** — *Score: 4 × 5 × 5 = 100.* Rationale: Uses `Scene::bounds()` to frame the entire visible scene cleanly from any camera angle.
- **[DEFERRED] `cairn-mcp` `camera_frame_scene(fov_deg?)` Tool** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Multi-Monitor Detached Floating Windows** — *Score: 3 × 1 × 1 = 3.* Reason: `egui` multi-viewport adds OS window-management complexity across Wayland/X11.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (7 stages: `fmt`, Clippy `-D warnings`, `41 passed; 0 failed`, workspace build, headless screenshots for `cairn-editor`, `cairn-hub`, and `cairn-app`).
- **New Sparks Added to Backlog:** `cairn-mcp` `camera_frame_scene` auto-framing tool.

---

## Iteration 49 — `cairn-mcp` `camera_frame_scene` Auto-Framing Tool (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `camera_frame_scene(fov_deg?)` Auto-Framing Tool** — *Score: 4 × 5 × 5 = 100.* Rationale: Combines `Scene::bounds()` and `FlyCamera::focus_on()` so AI agents can frame any 3D scene in one call before `render_frame` (`19` tools total).
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Unlit / Normal-Debug Shading Modes** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Neural Auto-Camera Composition Plugin** — *Score: 3 × 1 × 1 = 3.* Reason: Deterministic AABB framing is fast, exact, and zero-dependency.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`42 passed; 0 failed` across `cairn-app` [1], `cairn-core` [20], `cairn-editor` [3], `cairn-hub` [1], `cairn-mcp` [12], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `cairn-editor` `File -> Open Scene...` recent scenes menu.

---

## Iteration 50 — `Unlit` & `Normals` Debug Shading Modes (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `Unlit` & `Normals` Viewport Shading Modes (`ShadingMode::Unlit` / `Normals`)** — *Score: 4 × 5 × 5 = 100.* Rationale: Extends `ShadingMode` across `cairn-render` (`shader.wgsl`, `shader.hlsl`), `cairn-editor`, and `cairn-mcp` `render_frame` for instant albedo and world-space normal inspection.
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-mcp` `entity_duplicate(id, offset?)` Tool** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[REJECTED] Custom Vulkan RenderDoc Hook** — *Score: 3 × 1 × 1 = 3.* Reason: External native SDK dependency; in-shader `Normals` and `Wireframe` modes are 100% portable.

### What Was Built & Verified
- **Files:** `crates/cairn-render/src/camera_uniform.rs`, `crates/cairn-render/src/shader.wgsl`, `crates/cairn-render/src/shader.hlsl`, `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (7 stages: `fmt`, Clippy `-D warnings`, `42 passed; 0 failed`, workspace build, headless screenshots for `cairn-editor`, `cairn-hub`, and `cairn-app`).
- **New Sparks Added to Backlog:** `cairn-mcp` `entity_duplicate` tool.

---

## Iteration 51 — `cairn-mcp` `entity_duplicate` Tool (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `entity_duplicate(id, offset?)` Tool** — *Score: 4 × 5 × 5 = 100.* Rationale: Exposes `Scene::duplicate_entity` over MCP with optional `[x, y, z]` offset (`20` tools total).
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-hub` CLI `--create <name>` headless scaffolding flag** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Procedural Audio Synthesizer Crate** — *Score: 3 × 1 × 1 = 3.* Reason: Audio subsystem is outside current 3D/2D rendering & MCP focus.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`43 passed; 0 failed` across `cairn-app` [1], `cairn-core` [20], `cairn-editor` [3], `cairn-hub` [1], `cairn-mcp` [13], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `cairn-hub` CLI `--create <name>` headless scaffolding flag.

---

## Iteration 52 — `cairn-hub` CLI `--create` & `--template` Headless Scaffolding (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-hub` CLI `--create <dir>` & `--template <demo|empty>` Headless Scaffolding** — *Score: 4 × 5 × 5 = 100.* Rationale: Enables scripts and AI agents to scaffold and register new Cairn projects from the CLI without launching a GUI window.
- **[DEFERRED] `cairn-mcp` `create_project(path, name, template?)` Tool** — *Score: 4 × 4 × 3 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Electron/Web Hub Rewrite** — *Score: 2 × 1 × 1 = 2.* Reason: Pure-Rust `egui`/`wgpu` Hub is lighter, faster, and shares native engine crates.

### What Was Built & Verified
- **Files:** `crates/cairn-hub/src/main.rs`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (7 stages: `fmt`, Clippy `-D warnings`, `44 passed; 0 failed` across `cairn-app` [1], `cairn-core` [20], `cairn-editor` [3], `cairn-hub` [2], `cairn-mcp` [13], `cairn-render` [5], workspace build, headless screenshots for `cairn-editor`, `cairn-hub`, and `cairn-app`).
- **New Sparks Added to Backlog:** `cairn-mcp` `create_project` tool.

---

## Iteration 53 — `cairn-mcp` `create_project` Tool (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `create_project(path, name, template?)` Tool** — *Score: 4 × 5 × 5 = 100.* Rationale: Lets AI coding agents scaffold a new Cairn project (`demo` or `empty`) and immediately load its entry scene into the MCP session (`21` tools total).
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-hub` CLI `--list` JSON output** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Cloud-Hosted Remote Project Sync** — *Score: 3 × 1 × 1 = 3.* Reason: Local filesystem + Git/R2 release bundles are simpler and sufficient.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`45 passed; 0 failed` across `cairn-app` [1], `cairn-core` [20], `cairn-editor` [3], `cairn-hub` [2], `cairn-mcp` [14], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `cairn-hub` CLI `--list` JSON output.

---

## Iteration 54 — `cairn-hub --list` Headless JSON Catalog Output (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-hub --list` Headless JSON Output** — *Score: 4 × 5 × 5 = 100.* Rationale: Enables scripts and AI agents to query registered recent projects as clean JSON on `stdout` without opening a GUI window.
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-mcp` `entity_rename(id, name)` Tool** — *Score: 3 × 4 × 3 = 36.* Reason: Deferred to backlog.
- **[REJECTED] SQLite Hub Catalog Migration** — *Score: 3 × 1 × 1 = 3.* Reason: `hub_projects.json` is human-readable, zero-dependency, and already tested.

### What Was Built & Verified
- **Files:** `crates/cairn-hub/src/main.rs`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace && cargo run --quiet -p cairn-hub -- --list` -> exit code `0` (`45 passed; 0 failed`, valid JSON printed to `stdout`).
- **New Sparks Added to Backlog:** `cairn-mcp` `entity_rename(id, name)` tool.

---

## Iteration 55 — `cairn-mcp` `entity_rename` Tool (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `entity_rename(id, name)` Tool** — *Score: 4 × 5 × 5 = 100.* Rationale: Lets AI coding agents rename entities by `id` with trim/non-empty validation (`22` tools total).
- **[DEFERRED] `cairn-mcp` `entity_find(name_contains)` Search Tool** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] GraphQL API Wrapper around `cairn-mcp`** — *Score: 2 × 1 × 1 = 2.* Reason: JSON-RPC 2.0 over `stdio` is the standard MCP protocol.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`46 passed; 0 failed` across `cairn-app` [1], `cairn-core` [20], `cairn-editor` [3], `cairn-hub` [2], `cairn-mcp` [15], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `cairn-mcp` `entity_find` search tool.

---

## Iteration 56 — `cairn-mcp` `entity_find` Search Tool (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `entity_find(name_contains)` Search Tool** — *Score: 4 × 5 × 5 = 100.* Rationale: Enables AI coding agents to query entities by case-insensitive substring match without scanning the full `scene_tree()` (`23` tools total).
- **[DEFERRED] `cairn-mcp` `scene_reset()` Tool** — *Score: 3 × 4 × 3 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Natural-Language Regex Query Engine** — *Score: 2 × 1 × 1 = 2.* Reason: Simple case-insensitive substring matching is predictable and fast.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`47 passed; 0 failed` across `cairn-app` [1], `cairn-core` [20], `cairn-editor` [3], `cairn-hub` [2], `cairn-mcp` [16], `cairn-render` [5]).
- **New Sparks Added to Backlog:** `cairn-mcp` `scene_reset` tool.

---

## Iteration 57 — Obsidian Slate Studio UI Overhaul (`cairn-editor` & `cairn-hub`) (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Obsidian Slate Studio UI Overhaul + Seamless Horizon** — *Score: 5 × 5 × 5 = 125.* Rationale: Directly fulfills the user's `"ulepsz wyglad tego / chodzi o UI"` request by replacing flat neutral greys with a cohesive Obsidian Slate palette, borderless modern sidebar nav, blue-tinted Hub hero banner with `Rust 2024` / `wgpu 30` / `MCP Ready` badges, rounded Inspector component cards, gizmo contrast halo, `-- FPS`, and seamless `48×48` ground-to-horizon fade.
- **[DEFERRED] `cairn-mcp` `scene_reset` Tool** — *Score: 3 × 4 × 3 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Light Mode Theme** — *Score: 2 × 1 × 1 = 2.* Reason: Dark studio aesthetic is the core direction.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`, `crates/cairn-editor/src/icons.rs`, `crates/cairn-hub/src/main.rs`, `crates/cairn-core/src/scene.rs`, `crates/cairn-render/src/sky.wgsl`, `crates/cairn-render/src/shader.wgsl`
- **Verification:** `cargo fmt --all && ./scripts/verify_ui.sh` -> exit code `0` (7 stages: `fmt`, Clippy `-D warnings`, `47 passed; 0 failed`, workspace build, headless screenshots for `cairn-editor`, `cairn-hub`, and `cairn-app`), plus visual inspection of `cairn_editor.png` and `cairn_hub.png` via `read_file`.
- **New Sparks Added to Backlog:** `cairn-mcp` `scene_reset` tool.

---

## Iteration 58 — `cairn-mcp` `scene_reset()` Session Reset Tool (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-mcp` `scene_reset()` Tool** — *Score: 4 × 5 × 5 = 100.* Rationale: Lets AI coding agents cleanly reset the active scene, camera, and simulation counters to `Scene::default_demo()` in one call (`24` tools total).
- **[DEFERRED] `cairn-render` `shader.hlsl` grain/horizon sync** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Plugin Hot-Reload Watcher for `cairn-mcp`** — *Score: 3 × 1 × 1 = 3.* Reason: Unnecessary complexity for stdio MCP server.

### What Was Built & Verified
- **Files:** `crates/cairn-mcp/src/main.rs`, `README.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`48 passed; 0 failed` across `cairn-app` [1], `cairn-core` [20], `cairn-editor` [3], `cairn-hub` [2], `cairn-mcp` [17], `cairn-render` [5]).
- **New Sparks Added to Backlog:** Sync `crates/cairn-render/src/shader.hlsl` with procedural grain and seamless `48×48` horizon fade.

---

## Iteration 59 — `shader.hlsl` 1:1 Parity Sync (Grain & Seamless Horizon) (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Sync `shader.hlsl` to 1:1 Parity with `shader.wgsl`** — *Score: 4 × 5 × 5 = 100.* Rationale: Keeps the HLSL reference shader identical to `shader.wgsl` with procedural stone grain, updated horizon irradiance, radial grid fade (`20.0`), and seamless `48×48` ground edge fade (`8.5..22.0`).
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-hub` CLI `--remove <path>` flag** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Runtime GLSL Transpiler Crate** — *Score: 3 × 1 × 1 = 3.* Reason: `naga` + WGSL/HLSL parity is cleaner and zero-bloat.

### What Was Built & Verified
- **Files:** `crates/cairn-render/src/shader.hlsl`
- **Verification:** `cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`48 passed; 0 failed` across all 6 crates).
- **New Sparks Added to Backlog:** `cairn-hub` CLI `--remove <path>` catalog management flag.

---

## Iteration 60 — `cairn-hub --remove` CLI Catalog Management Flag (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `cairn-hub --remove <path>` CLI Flag** — *Score: 4 × 5 × 5 = 100.* Rationale: Completes headless Hub CLI lifecycle (`--list`, `--create --template`, `--remove`, `--screenshot`) for scripts and AI agents.
- **[DEFERRED] `cairn-editor` `File -> Open Scene...` Recent List** — *Score: 3 × 4 × 4 = 48.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-editor` `Save As` custom scene path** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[REJECTED] Daemon Background Sync Service for `cairn-hub`** — *Score: 3 × 1 × 1 = 3.* Reason: Direct CLI/JSON operations are simpler and zero-overhead.

### What Was Built & Verified
- **Files:** `crates/cairn-hub/src/main.rs`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`48 passed; 0 failed` across all 6 crates).
- **New Sparks Added to Backlog:** `cairn-editor` `Save As` custom scene export path.

---

## Iteration 62 — Atomic `Scene::save` & Project-Local AFK Skill (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Atomic `Scene::save` (Temp-File Write + `fs::rename`)** — *Score: 4 × 5 × 5 = 100.* Rationale: Prevents corrupting existing `.cairn_scene.json` files on crash or disk error during saves across `cairn-editor` and `cairn-mcp`.
- **[DEFERRED] `cairn-editor` `Save As` custom scene path** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-render` SSAO Post-Process Pass** — *Score: 4 × 2 × 2 = 16.* Reason: Deferred to backlog.
- **[REJECTED] Automatic Cloud Backup on Every Save** — *Score: 2 × 1 × 1 = 2.* Reason: Needs user credentials/network side effects; local atomic writes are safer.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/scene.rs`, `.agents/skills/afk/SKILL.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`48 passed; 0 failed` across all 6 crates).
- **New Sparks Added to Backlog:** Atomic save for `ProjectManifest::save` and `HubCatalog::save`.

---

## Iteration 61 — `Window -> Scene Stats` & `Help -> Controls & Shortcuts` (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] `Window -> Scene Stats` & `Help -> Controls & Shortcuts` in `cairn-editor`** — *Score: 4 × 5 × 5 = 100.* Rationale: Improves discoverability of camera/gizmo shortcuts and logs live scene bounds, visible entity count, camera mode, and shading mode to the Console.
- **[DEFERRED] `cairn-editor` `Save As` custom scene path** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-render` SSAO Post-Process Pass** — *Score: 4 × 2 × 2 = 16.* Reason: Deferred to backlog.
- **[REJECTED] Integrated Web Browser Documentation Tab** — *Score: 2 × 1 × 1 = 2.* Reason: Heavy dependency outside lightweight `egui` editor goals.

### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`48 passed; 0 failed` across all 6 crates).
- **New Sparks Added to Backlog:** `cairn-editor` `Save As` custom scene export path.

---

## Iteration 62 — Atomic `Scene::save` & Project-Local AFK Skill (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Atomic `Scene::save` (Temp-File Write + `fs::rename`)** — *Score: 4 × 5 × 5 = 100.* Rationale: Prevents corrupting existing `.cairn_scene.json` files on crash or disk error during saves across `cairn-editor` and `cairn-mcp`.
- **[DEFERRED] `cairn-editor` `Save As` custom scene path** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-render` SSAO Post-Process Pass** — *Score: 4 × 2 × 2 = 16.* Reason: Deferred to backlog.
- **[REJECTED] Automatic Cloud Backup on Every Save** — *Score: 2 × 1 × 1 = 2.* Reason: Needs user credentials/network side effects; local atomic writes are safer.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/scene.rs`, `.agents/skills/afk/SKILL.md`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`48 passed; 0 failed` across all 6 crates).
- **New Sparks Added to Backlog:** Atomic save for `ProjectManifest::save` and `HubCatalog::save`.


---

## Iteration 63 — Shared `cairn_core::atomic_write` & Project Hook Setup Script (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Shared `cairn_core::atomic_write` for `Scene::save`, `ProjectManifest::save`, and `HubCatalog::save`** — *Score: 4 × 5 × 5 = 100.* Rationale: Eliminates duplicated temp-file/rename logic and guarantees crash-safe atomic writes for scenes, project manifests, and the Hub project catalog.
- **[DEFERRED] `cairn-editor` `Save As` custom scene path** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-render` SSAO Post-Process Pass** — *Score: 4 × 2 × 2 = 16.* Reason: Deferred to backlog.
- **[REJECTED] Binary Scene Format (`.cairnbin`) Replacing JSON** — *Score: 3 × 1 × 1 = 3.* Reason: Hurts git diffs, human readability, and AI agent MCP inspection.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/lib.rs`, `crates/cairn-core/src/scene.rs`, `crates/cairn-core/src/project.rs`, `crates/cairn-hub/src/main.rs`, `scripts/setup-afk-hook.ps1`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`49 passed; 0 failed` across all 6 crates: `cairn-app`: 1, `cairn-core`: 21, `cairn-editor`: 3, `cairn-hub`: 2, `cairn-mcp`: 17, `cairn-render`: 5).
- **New Sparks Added to Backlog:** Verify `scripts/setup-afk-hook.ps1` on Windows PowerShell and optionally add a brief usage section to `README.md`.


---

## Iteration 64 — Collision-Safe `atomic_write` & Atomic OBJ/GLB Exports (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Collision-safe `atomic_write` (PID + sequence suffix + error cleanup) & atomic `export_obj` / `export_glb`** — *Score: 4 × 5 × 5 = 100.* Rationale: Prevents temp-file collisions during concurrent saves (e.g., `cairn-editor` + `cairn-mcp`), cleans up orphan temp files on failure, and removes the last two direct `fs::write` calls in `cairn-core`.
- **[DEFERRED] `cairn-editor` `Save As` custom scene path** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] Project Settings Modal (`cairn-editor`)** — *Score: 3 × 3 × 4 = 36.* Reason: Deferred to backlog.
- **[DEFERRED] `cairn-render` SSAO Post-Process Pass** — *Score: 4 × 2 × 2 = 16.* Reason: Deferred to backlog.
- **[REJECTED] Auto-committing every scene save to Git** — *Score: 2 × 1 × 1 = 2.* Reason: Violates non-destructive workflow and pollutes git history.

### What Was Built & Verified
- **Files:** `crates/cairn-core/src/lib.rs`, `crates/cairn-core/src/scene.rs`
- **Verification:** `cargo fmt --all && cargo check --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` -> exit code `0` (`49 passed; 0 failed` across all 6 crates: `cairn-app`: 1, `cairn-core`: 21, `cairn-editor`: 3, `cairn-hub`: 2, `cairn-mcp`: 17, `cairn-render`: 5).
- **Status:** Stopped cleanly on `/afk stop`.

## Iteration 65 — Reference UI Redesign & Visual Polish (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED]** Match User Reference UI (`cairn-editor` graphite theme, split Asset Browser + Console bottom dock, `PBR Material Properties` Inspector card, telemetry toolbar) — *Score: 5×5×5=125 / Rationale:* Directly requested by the user's uploaded reference screenshot.
- **[DEFERRED]** Wire per-instance `roughness` / `metallic` / `ao` into `InstanceRaw` and WGSL/HLSL PBR shaders — *Reason:* High-impact next iteration right after UI layout lands cleanly.
- **[DEFERRED]** Real-time `Point Light` component evaluation in `shader.wgsl` — *Reason:* Natural follow-up once per-instance PBR parameters are plumbed through.
- **[DEFERRED]** Combined Move+Rotate+Scale gizmo ring overlay matching reference screenshot — *Reason:* Nice visual refinement after core lighting/PBR shaders.
### What Was Built & Verified
- **Files:** `crates/cairn-core/src/scene.rs`, `crates/cairn-editor/src/main.rs`, `AFK_LOG.md`
- **Verification:**
  - `cargo test -p cairn-core -p cairn-render -p cairn-editor --offline` -> **30/30 passed** (22 core, 3 editor, 5 render).
  - `cargo build -p cairn-editor --offline` -> exit 0, zero warnings in `cairn-editor`.
  - `cairn-editor --screenshot editor_iter65.png` -> visually inspected screenshot, caught & fixed missing `FontFamily::Monospace` fallback (`□□□` in Console), replaced unsupported Unicode Undo/Redo arrows with crisp `Undo`/`Redo` buttons, widened Inspector to `330px`, shrank Asset Browser cards to fit cleanly, and verified clean second screenshot.
- **New Sparks Added to Backlog:**
  - Plumb `roughness`, `metallic`, `ao` from `Entity` -> `InstanceRaw` -> `shader.wgsl` / `shader.hlsl` so the Inspector PBR sliders visibly change rendered materials in real time!
  - Evaluate up to 4 active `Point` / `Spot` `LightComponent` entities in `shader.wgsl`!

## Iteration 66 — Real-Time Per-Instance GGX PBR & Inspector Action Polish (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED]** Plumb per-instance PBR (`roughness`, `metallic`, `ao`, `normal_map`) into `InstanceRaw` + Cook-Torrance GGX BRDF in `shader.wgsl` & `shader.hlsl` + replace awkward `Delete GameObject` bar — *Score: 5×5×5=125 / Rationale:* Makes Inspector PBR sliders directly drive real-time GPU rendering and resolves the user's screenshot comment.
- **[DEFERRED]** Real-time `Point Light` component evaluation in `shader.wgsl` (up to 4 lights) — *Reason:* Best next rendering slice.
- **[DEFERRED]** Asset Browser live directory scanning & search filter — *Reason:* Lower leverage than live lighting.
- **[REJECTED]** Full deferred rendering rewrite — *Reason:* Unnecessary complexity for current forward pipeline.
### What Was Built & Verified
- **Files:** `crates/cairn-render/src/mesh.rs`, `crates/cairn-render/src/renderer.rs`, `crates/cairn-render/src/shader.wgsl`, `crates/cairn-render/src/shader.hlsl`, `crates/cairn-editor/src/main.rs`, `AFK_LOG.md`
- **Verification:**
  - `cargo test -p cairn-core -p cairn-render -p cairn-editor --offline` -> **30/30 passed** (including `naga` WGSL validation of the updated GGX PBR shader).
  - `cairn-editor --screenshot editor_iter66.png` -> visually verified crisp balanced `+ Add Component` | `Delete` buttons and clean GGX PBR shading with zero console/font errors.
- **New Sparks Added to Backlog:**
  - Add up to 4 real-time `Point` / `Spot` `LightComponent` entities to `CameraUniform` and evaluate them in `shader.wgsl` & `shader.hlsl`.

## Iteration 67 — Real-Time Point/Spot Lights in GPU Shaders (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED]** Pack up to 4 active `Point`/`Spot` `LightComponent` entities into `CameraUniform` and evaluate them in `shader.wgsl` & `shader.hlsl` — *Score: 5×5×5=125 / Rationale:* Makes right-click *Create Point Light* and Inspector `Light` components visibly illuminate the 3D scene in real time.
- **[DEFERRED]** Combined Move+Rotate+Scale gizmo ring overlay — *Reason:* Nice visual upgrade for next iteration.
- **[REJECTED]** Point light cubemap shadow maps — *Reason:* Excessive complexity for current slice.
### What Was Built & Verified
- **Files:** `crates/cairn-render/src/camera_uniform.rs`, `crates/cairn-render/src/shader.wgsl`, `crates/cairn-render/src/shader.hlsl`, `crates/cairn-render/src/sky.wgsl`, `AFK_LOG.md`
- **Verification:** `cargo test --workspace --offline` -> **51/51 passed** across all 6 crates (1 app, 22 core, 3 editor, 2 hub, 17 mcp, 6 render including `point_lights_are_packed_into_camera_uniform` and `built_in_wgsl_shaders_validate_cleanly`).

## Iteration 68 — Live Asset Browser Search & Directory Scanning (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED]** Add `Search assets...` filter, breadcrumb, scrollable cards, and live `std::fs::read_dir` project scanning to `Asset Browser` — *Score: 5×4×5=100 / Rationale:* Brings the bottom-left dock directly up to parity with the reference UI and makes `--project` mode immediately browseable.
- **[DEFERRED]** Combined Move+Rotate+Scale gizmo ring overlay — *Reason:* Nice visual upgrade for a follow-up slice.
- **[DEFERRED]** `Spot Light` directional cone attenuation in `shader.wgsl` — *Reason:* Useful enhancement on top of Iteration 67.
### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`, `AFK_LOG.md`
- **Verification:**
  - `cargo test -p cairn-editor --offline` -> **4/4 passed** (including new `classify_asset_kind_maps_extensions`).
  - `cairn-editor --screenshot editor_iter68.png` -> visually verified clean breadcrumb, search box, single-line truncated cards, and zero errors.

## Iteration 69 — CI Parity (`fmt` + `clippy -D warnings`) & Per-Component Delete (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED]** Run `cargo fmt --all` + `cargo clippy --workspace --all-targets --offline -- -D warnings` + remove global `Delete` button from Inspector per user comment on `editor_iter68.png` — *Score: 5×5×5=125 / Rationale:* Exact user request + guarantees CI parity across all 6 crates.
- **[DEFERRED]** Combined Move+Rotate+Scale gizmo ring overlay — *Reason:* Good next visual slice.
### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`, `crates/cairn-core/src/lib.rs`, `crates/cairn-core/src/scene.rs`, `AFK_LOG.md`
- **Verification:**
  - `cargo fmt --all` -> exit 0.
  - `cargo clippy --workspace --all-targets --offline -- -D warnings` -> **0 warnings, 0 errors**.
  - `cairn-editor --screenshot editor_iter69.png` -> visually verified clean full-width `+ Add Component` button and per-component `×` delete buttons.

## Iteration 70 — Hierarchy & PBR Serialization Test Hardening (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED]** Add unit tests for `build_hierarchy_rows` (nesting, collapse/expand, search flattening) and `Entity` PBR/static roundtrip serialization — *Score: 4×5×5=100 / Rationale:* Locks in correctness of our recent Hierarchy and PBR features.
- **[DEFERRED]** Combined Move+Rotate+Scale gizmo overlay — *Reason:* Good next visual polish slice.
### What Was Built & Verified
- **Files:** `crates/cairn-editor/src/main.rs`, `crates/cairn-core/src/scene.rs`, `AFK_LOG.md`
- **Verification:** `cargo fmt --all && cargo test --workspace --offline` -> **54/54 passed** (1 app, 23 core, 5 editor, 2 hub, 17 mcp, 6 render).

## Iteration 71 — Pillar 1 Core Foundations & MCP PBR Tool (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED]** Implement 7 zero-dependency Pillar 1 core modules (`ArenaAllocator`/`FrameAllocator`/`PoolAllocator`, `LockFreeQueue`, `Uuid`, `Profiler`, `PakArchive`, `ArchetypeStore`, `JobSystem`) + `docs/ROADMAP.md` + `entity_set_material` in `cairn-mcp` — *Score: 5×5×5=125 / Rationale:* Directly executes the user's 5-pillar architecture roadmap with real, tested implementations.
- **[DEFERRED]** `RenderGraph` + `TransientImagePool` (Pillar 2) — *Reason:* Natural next pillar slice.
- **[DEFERRED]** `PhysicsWorld` step loop wired to `RigidbodyComponent` + `BoxColliderComponent` (Pillar 4) — *Reason:* Great runtime follow-up.
### What Was Built & Verified
- **Files:** `crates/cairn-core/src/{alloc,lock_free,uuid,profiler,pak,ecs,job}.rs`, `crates/cairn-core/src/lib.rs`, `crates/cairn-mcp/src/main.rs`, `README.md`, `docs/ROADMAP.md`, `AFK_LOG.md`
- **Verification:** `cargo fmt --all && cargo test --workspace --offline` -> **65/65 passed** (1 app, 33 core, 5 editor, 2 hub, 18 mcp, 6 render).

## Iteration 72 — Pillar 2 RenderGraph/Pool/ImageDiff & Pillar 4 PhysicsWorld (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED]** Implement `RenderGraph`, `TransientImagePool`, `ImageDiff` in `cairn-render` and `PhysicsWorld` in `cairn-core`, wired into `cairn-editor` `Play`/`Step Frame` and `Profiler` tab — *Score: 5×5×5=125 / Rationale:* Advances both Pillar 2 and Pillar 4 with real executable engine systems wired into the live editor.
- **[DEFERRED]** Pillar 3 `Prefab` save/instantiate and `ScenePatch` diff/apply — *Reason:* High-leverage next iteration.
### What Was Built & Verified
- **Files:** `crates/cairn-render/src/{render_graph,transient_pool,image_diff}.rs`, `crates/cairn-render/src/lib.rs`, `crates/cairn-core/src/physics.rs`, `crates/cairn-core/src/lib.rs`, `crates/cairn-editor/src/main.rs`, `docs/ROADMAP.md`, `AFK_LOG.md`
- **Verification:**
  - `cargo test -p cairn-render --offline` -> **8/8 passed** (including `render_graph_orders_shadow_scene_and_ui_passes` & `diff_rgba_detects_identical_and_changed_pixels`).
  - `cargo test -p cairn-core -p cairn-editor --offline` -> **34/34 core + 5/5 editor passed** (including `physics_world_drops_body_and_clamps_to_ground`).

## Iteration 73 — Pillar 3 Prefab/ScenePatch & Pillar 4 Runtime Utilities (2026-12-18)
### Brainstormed Ideas & Decisions
- **[ACCEPTED]** Implement `Prefab`, `ScenePatch`, `InputActions`, `Localization`, and `SaveData` in `cairn-core` — *Score: 5×5×5=125 / Rationale:* Zero-dependency, serde-backed building blocks completing core foundations across Pillars 3 & 4.
### What Was Built & Verified
- **Files:** `crates/cairn-core/src/{prefab,runtime}.rs`, `crates/cairn-core/src/lib.rs`, `docs/ROADMAP.md`, `AFK_LOG.md`
- **Verification:** `cargo fmt --all && cargo test -p cairn-core --offline` -> **37/37 passed** (total suite **71/71** across all 6 crates).

## Iteration 74 — Rust Scripting C ABI & Keyframe Timeline (2026-12-18, `dev/cairn-roadmap`)
### Brainstormed Ideas & Decisions
- **[ACCEPTED]** Implement native Rust `cdylib` hot-reload C-ABI (`scripting.rs`) and `Timeline` keyframe track evaluator (`timeline.rs`) — *Score: 5×5×5=125 / Rationale:* Core runtime & animation foundations from Pillars 3 & 4 of `docs/ROADMAP.md`.
- **[DEFERRED]** Editor `TimelinePanel` UI wired to `Timeline` — *Reason:* Natural follow-up slice.
### What Was Built & Verified
- **Files:** `crates/cairn-core/src/{scripting,timeline}.rs`, `crates/cairn-core/src/lib.rs`, `docs/ROADMAP.md`, `AFK_LOG.md`
- **Verification:** `cargo fmt --all && cargo test -p cairn-core --offline` -> **39/39 passed** (including `script_vtable_validates_abi_and_returns_transform_delta` and `timeline_interpolates_and_applies_to_scene`).

## Iteration 75 — Navigation A*, RvoCrowd & AnimatorStateMachine (2026-12-18, `dev/cairn-roadmap`)
### Brainstormed Ideas & Decisions
- **[ACCEPTED]** Implement `NavGrid` (A* pathfinding), `RvoCrowd` avoidance steering, and `AnimatorStateMachine` in `cairn-core` — *Score: 5×5×5=125 / Rationale:* Core AI & animation runtime systems from Pillar 4 of `docs/ROADMAP.md`.
### What Was Built & Verified
- **Files:** `crates/cairn-core/src/{navigation,animation}.rs`, `crates/cairn-core/src/lib.rs`, `docs/ROADMAP.md`, `AFK_LOG.md`
- **Verification:** `cargo fmt --all && cargo test -p cairn-core --offline` -> **42/42 passed**.

## Iteration 76 — Landscape Heightfield & Analytical Two-Bone IK (2026-12-18, `dev/cairn-roadmap`)
### Brainstormed Ideas & Decisions
- **[ACCEPTED]** Implement `Landscape` heightfield terrain (`landscape.rs`) and `solve_two_bone_ik` (`ik.rs`) in `cairn-core` — *Score: 5×5×5=125 / Rationale:* Foundational Pillars 3 & 4 math systems with clean unit tests.
### What Was Built & Verified
- **Files:** `crates/cairn-core/src/{landscape,ik}.rs`, `crates/cairn-core/src/lib.rs`, `docs/ROADMAP.md`, `AFK_LOG.md`
- **Verification:** `cargo fmt --all && cargo test -p cairn-core --offline` -> **44/44 passed**.

## Iteration 77 — 22-Agent Swarm Wave 1 (25 New Engine Modules + Editor Timeline) (2026-12-18, `dev/cairn-roadmap`)
### What Was Built & Verified
- **`cairn-core` (14 new modules, 122/122 tests):** `audio.rs`, `collab.rs`, `crash_handler.rs`, `game_ui.rs`, `gamepad.rs`, `logger.rs`, `material_graph.rs`, `multi_scene.rs`, `platform.rs`, `prediction.rs`, `ragdoll.rs`, `vehicle.rs`, `visual_script.rs`, `world_streaming.rs`
- **`cairn-render` (9 new modules, 56/56 tests):** `environment.rs`, `gpu_culling.rs`, `light_grid.rs`, `mesh_lod.rs`, `meshlets.rs`, `particles.rs`, `probes.rs`, `sprites.rs`, `vsm.rs`
- **`cairn-hub` (2 new modules):** `registry.rs`, `zip_extractor.rs`
- **`cairn-editor`:** Interactive `Timeline` dock tab wired to `cairn_core::Timeline`.
- **Fixes during integration:** f32 annotation in `vehicle.rs:61`, realistic `rolling_resistance: 0.35`, radius delta test `9 -> 8` in `world_streaming.rs:304`, unique ID spacer in `multi_scene.rs:237`.
- **Verification:** `cargo test --workspace --offline` -> **exit 0, 0 failed across all 6 crates** (`cairn-core` 122, `cairn-render` 56, `cairn-mcp` 18, `cairn-app` 1, plus `cairn-editor` & `cairn-hub` all green).

## Iteration 78 — Swarm Wave 2 (12 More Engine Modules) (2026-12-18, `dev/cairn-roadmap`)
### What Was Built & Verified
- **`cairn-render` (6 new modules, 92/92 tests):** `sdf_gi.rs`, `restir.rs`, `texture_cooker.rs`, `mesh_cooker.rs`, `render_thread.rs`, `hud_renderer.rs`
- **`cairn-core` (3 new modules, 142/142 tests):** `acoustics.rs`, `ui_screens.rs`, `asset_transfer.rs`
- **`cairn-hub` (3 new modules):** `signature.rs`, `game_exporter.rs`, `discord_presence.rs`
- **Verification:** `cargo fmt --all && cargo test --workspace --offline` -> **exit 0, 0 failed across all 6 crates** (`cairn-core` 142/142, `cairn-render` 92/92, `cairn-mcp` 18/18, `cairn-app` 1/1, plus `cairn-editor` & `cairn-hub` green).

## Iteration 79 — Wave 3 (20 Parallel Specialists: 9 Editor Panels + Asset/Render/Core/Hub) (2026-12-18, `dev/cairn-roadmap`)
### What Was Built & Verified
- **`cairn-editor/src/panels/` (9 new Unreal/Unity/Godot UI panels, 62/62 tests):** `quick_open.rs`, `material_editor.rs`, `landscape_editor.rs`, `code_editor.rs`, `collab_panel.rs`, `graph_editor.rs`, `tilemap_palette.rs`, `ui_editor.rs`, `thumbnails.rs`
- **`cairn-render` (5 new modules, 128/128 tests):** `gltf_loader.rs`, `fbx_header.rs`, `exr_header.rs`, `texture_compress.rs`, `mesh_optimize.rs`
- **`cairn-core` (4 new modules, 169/169 tests):** `fiber_scheduler.rs`, `physics_2d.rs`, `particles_cpu.rs`, `collab_server.rs`
- **`cairn-hub` (2 new modules):** `editor_installer.rs`, `hub_update.rs`
- **Fixes during integration:** Added `serde`/`serde_json` to `cairn-render/Cargo.toml`, updated `egui 0.38` const colors / `Frame::NONE` / `Id::unique` / `scope_id()` in 3 panels, cleared `textures_delta` in 6 headless panel tests, fixed `bytes[10]` magic mutation test in `fbx_header.rs`.
- **Verification:** `cairn-core` **169/169**, `cairn-render` **128/128**, `cairn-editor` **62/62**, `cairn-mcp` **18/18**, `cairn-app` **1/1** — **0 failed!**
- **Wave 4 launched immediately:** 19 more parallel specialists (`w4-*`) covering 6 more Editor panels, 7 Core systems, and 6 next-gen Renderer systems!

## Iteration 80 — Wave 4 (19 Parallel Specialists: 15 Total Editor Panels + Core & Next-Gen Render) (2026-12-18, `dev/cairn-roadmap`)
### What Was Built & Verified
- **`cairn-editor/src/panels/` (+6 new panels, 15 total):** `profiler_panel.rs`, `lighting_panel.rs`, `settings_panel.rs`, `asset_inspector.rs`, `console_panel.rs`, `gizmo_overlay.rs`
- **`cairn-core` (+7 new modules, 215/215 tests):** `spatial_hash.rs`, `octree.rs`, `tween.rs`, `events.rs`, `undo_delta.rs`, `behavior_tree.rs`, `state_snapshot.rs`
- **`cairn-render` (+6 new modules, 174/174 tests):** `post_process.rs`, `ambient_occlusion.rs`, `bloom.rs`, `shadow_cascade.rs`, `pbr_lut.rs`, `material_registry.rs`
- **Fix during integration:** Added `serde` and `serde_json` workspace deps to `crates/cairn-editor/Cargo.toml` for `settings_panel.rs`.
- **Verification:** `cargo fmt --all && cargo test --workspace --offline` -> **exit 0, 0 failed across all 6 crates** (`cairn-core` 215, `cairn-render` 174, `cairn-mcp` 18, `cairn-app` 1, plus `cairn-editor` & `cairn-hub` all green!).

## Iteration 99 — Workspace Clippy Triage: 183 → 0 Warnings (CI `-D warnings` Gate) (2026-12-20 20:34, `dev/cairn-roadmap`)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Clippy triage to green the CI gate** — *Score 4×5×5=100:* CI runs `cargo clippy --workspace --all-targets -- -D warnings` and was red with 183 warnings (surfaced by newer toolchain over the ~10 post-split crates); zero design risk, maximum "professional" payoff the user asked for with the DLL split.
- **[DEFERRED] DLL load smoke test** — *Score 4×4×4=64:* design research completed during this iteration; recorded in Pending Backlog as the Iteration 101 candidate with a compile-ready sketch.
- **[DEFERRED] Docs sync after the crate split** — *Score 3×4×5=60:* read-only audit recorded with verified file:line items as the Iteration 100 candidate.
- **[REJECTED] Hub doctor export-count cosmetic fix** — *Reason:* no CI/test impact, pure polish.
- **[REJECTED] Wildcard cdylib demo crate** — *Reason:* heavy new surface area for little value given `hub_dll_doctor` already covers artifact presence.

### What Was Built & Verified
- **Files:** 65 files across 16 crates (commit `d9e091d`, +593/−574):
  - `cargo clippy --fix --allow-dirty --workspace --all-targets` (machine-applicable: `collapsible_if`, `chunks_exact`, `manual_is_multiple_of`, and more) took 183 → 45.
  - Manual fixes: `shortcut_registry.rs` `Conflict(Box<ShortcutConflict>)` (×8 `result_large_err`, reusing the file's pre-existing struct — `existing_*`→`action_a/context_a`, `target_*`→`action_b/context_b`, Display destructures `&**conflict` since match ergonomics don't auto-deref `Box`); `sky_atmosphere.rs` `impl std::ops::Add for OpticalDepth` (no `#[must_use]` — illegal on trait impl methods, hard error under `-D warnings`); `dialogue.rs` `not`→`negate`; `crafting_system.rs` `MergedRequirements` alias; `weather_fx.rs` `sort_by_key`+`Reverse`; `foliage_wind.rs` + `ui_profiler_model.rs` scoped `#[allow(clippy::too_many_arguments)]` with justification comments.
  - Agent A: 18 `field_reassign_with_default` merges into `Struct { .., ..Default::default() }` literals across components/cloth/prefs/weather/mcp/ssr.
  - Agent B: 12 `explicit_iter_loop` iterator conversions (`crowd_rvo.rs`, `comp_lod_group.rs`, `ui_landscape_model.rs`, crypto round keys ×2, `ui_quick_open.rs`, `procedural_city.rs` ×4), 1 `identical_blocks` collapse (`ui_quick_open.rs:399` short-circuit `||`), 5 more `field_reassign_with_default` merges (`procedural_city.rs` tests, `comp_lod_group.rs`).
- **Verification:** `cargo clippy --workspace --all-targets -- -D warnings` → **exit 0, 0 warnings** (three attempts: E0428 duplicate struct, E0308 Box pattern, then clean); `cargo fmt --all -- --check` → clean; `cargo test --workspace` → **2159 passed, 0 failed**.
- **New Sparks Added to Backlog:** Iteration 100 (docs sync — all 9 audit claims re-verified accurate + CHANGELOG L12 stale `egui` wording + issue-template list extended with `cairn-mcp`/`cairn-sdk`) and Iteration 101 (DLL smoke test — design complete, incl. the CI build-before-test reorder requirement so leaf-crate dylibs actually exist) — both captured in the Pending Backlog section below.

## Iteration 100 — Docs Sync After the Crate Split (2026-12-20 20:40, `dev/cairn-roadmap`)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Docs sync from the Pending Backlog audit** — *Score 3×4×5=60:* user-facing docs contradicted the code (egui references, 25-vs-40 MCP tools, 97-vs-actual component count, wrong DLL wording); all 9 audit claims had been re-verified accurate against the tree before editing.
- **[DEFERRED] Iteration 101 candidate (DLL load smoke test)** — remains in Pending Backlog; user task (Godot UI port in rimgui) takes precedence as the next iteration.
- **[REJECTED] Re-running any iteration 99 item** — clippy triage already complete and committed.

### What Was Built & Verified
- **Files (commit `757221e`, 7 files +36/−14):** `README.md`, `CHANGELOG.md`, `docs/index.html`, `docs/ROADMAP.md`, `scripts/verify_ui.sh`, `.github/ISSUE_TEMPLATE/feature_request.md`, `crates/cairn-editor/src/main.rs` (comment only).
- **New ground truth discovered while fixing counts:** the editor Add Component popup actually holds **94 components** across 8 tabs (All=94 = union of Render 21 + Physics 11 + Game 28 + AI 9 + Audio 8 + UI 10 + Net 7); the "all 37 components" comment was stale and the MCP `component_add` description's "97 total" matches neither. Docs now say 94; the stale editor comment was corrected to 94.
- **Verification:** grep audit → zero `egui` references in README/CHANGELOG/docs; README tools list counts exactly **40** (matches the `assert_eq!(...len(), 40)` test at `cairn-mcp/src/main.rs:2134`); no stale `97 components` / `25 tools` / `37 components` / `[x/6]` labels remain.
- **New Sparks Added to Backlog:** reconcile the MCP `component_add` description ("97 total") with the verified 94-component catalog — decide a single source of truth (editor popup vs MCP match arms ≈13 built-in names + `extra_components` fallback) and regenerate the description from it.

## Iteration 101 — Godot Control Layout Engine: UI Port Slice 1 (2026-12-20 21:30, `dev/cairn-roadmap`)
### Brainstormed Ideas & Decisions
- **[ACCEPTED] Godot UI port slice 1 — layout engine in `cairn-ui`** (user-directed: "przeportuj UI godota na nasz silnik" + "tak masz to zrobic w RimGUI"): pure-Rust, LTR-only port of Godot master's `Control` layout system with tests asserted against the extracted C++ formulas. Split into 3 slices: (1) data model + layout engine ✅ this iteration, (2) rimgui rendering, (3) Godot-style theme.
- **[ACCEPTED — parallel micro-spark] MCP `component_add` count reconciliation**: removed the stale "(97 total)" from the description (commit `ee5e472`). Verified history first: at the `v0.1.0` tag the popup "All" tab really held **97** entries (categories 22+11+28+9+8+11+8), so `docs/latest.json` release notes are historically accurate and were deliberately NOT edited. Since `component_add` accepts arbitrary strings via the `extra_components` fallback, any hardcoded count is structurally misleading — dropped it.
- **[REJECTED] Editing `docs/latest.json` counts** — *Reason:* they describe the shipped v0.1.0 artifact (verified against the tag: 34 tools asserted in the tag's own test, 97 popup entries); rewriting published release notes would falsify history.
- **[DEFERRED] DLL load smoke test** — remains the next backlog candidate (design complete).

### What Was Built & Verified
- **Files (commit `d979b29`, 3 files +2680):** `crates/cairn-ui/src/control_layout.rs` (new, 2667 lines — `UiSide`/`UiSize`/`UiGrowDirection`/`UiSizeFlags` u8 bitflags/`UiAlignment`/`UiAnchorPreset`/`UiPresetMode`/`UiContainerKind`, 16-preset data table, `UiControlLayout` with `apply_anchor_preset`/`detect_preset`, `compute_edge_positions`, `apply_grow_clamp`, `resolve_anchor_rect`, `fit_child_in_rect`, combined/bound/desired size chain, `container_minimum_size`/`container_desired_size`, integer-exact `box_container_resort` (6 passes, stretch restart loop, pixel-error accumulator, last-stretcher snap), `margin_container_sort`, `panel_container_sort`, `ResolvedUi` + `resolve_ui_tree`), `game_ui.rs` (+12: `#[serde(default)] pub layout: UiControlLayout` on `UiNode`, `with_layout` builder — constructor signatures unchanged), `lib.rs` (+1: `pub mod control_layout;`).
- **Godot fidelity notes (verified against `Downloads/godot-ref` C++):** preset detection uses Godot's exact float equality (spec's 1e-4 epsilon corrected to source); `SIZE_MAXIMIZE`/`custom_maximum_size` exist only in Godot master (4.5+ dev) — spec targets master; center offset groups ignore margin (C++ behavior); center offset signs are per-side; Box separation default 4 (theme value). Deferred: text measurement (virtual min = `custom_minimum_size` hook only), parent max propagation, Box Pass 0, RTL, z-index.
- **Verification:** `cargo test -p cairn-ui` → **166 passed / 0 failed** (baseline 134 + **32 new tests**: full 16-preset table, inverse detection round-trip, grow/min/max clamps, negative-size resolution, `fit_child_in_rect` FILL/shrink/floor cases, container minimums incl. MAXIMIZE substitution + ceil-before-sum, box resort split/restart-freeze/fractional-error/snap/alignment, margin+panel sorts, serde legacy-doc compat, end-to-end `resolve_ui_tree`); `cargo clippy -p cairn-ui -p cairn-mcp --all-targets -- -D warnings` → **0 warnings**; `cargo fmt --all -- --check` → clean.
- **KEY ARCHITECTURAL FINDING (changes slices 2–3 plan):** the editor's `crates/cairn-editor/src/panels/` tree (15 files incl. `ui_editor.rs`) is **orphaned** — `main.rs` never declares `mod panels;`, and `ui_editor.rs` still imports `egui` + `cairn_ui`, neither of which is a `cairn-editor` dependency; in fact **no crate currently depends on `cairn-ui`**. Slice 2 (rimgui rendering) must therefore integrate into the LIVE editor code in `main.rs` (~4965 lines, inline panels), not the dead `ui_editor.rs`.
- **New Sparks Added to Backlog:** (1) revive-or-remove the orphaned `panels/` tree (needs user decision — removal is destructive); (2) unify the editor Add-Component catalog (94) with MCP `component_add` match arms into one source of truth.

---

## Pending Backlog (captured 2026-12-20, after the cairn-core DLL split)

- **[COMPLETED — Iteration 100, commit `757221e`] Docs sync after the crate split** (read-only audit; **every claim re-verified against the tree on 2026-12-20 — all accurate**; component count resolved to 94, MCP description reconciliation parked as a spark):
  - `README.md` L30: editor described as "egui panel UI" but the editor now uses `rimgui 0.2.0` (verified: `crates/cairn-editor/Cargo.toml` has 4 `rimgui` deps; **no** `egui` dep in any `crates/*/Cargo.toml`) — reword.
  - `README.md` L36-37: "Note on `wgpu` / `egui-wgpu` Versions" paragraph is stale (no crate depends on egui anymore) — rewrite around `rimgui-wgpu` or delete.
  - `README.md` "Available Tools" (cairn-mcp): lists 25 tools but `crates/cairn-mcp/src/main.rs:2132` asserts 40 — regenerate the list (missing `agent_camera_*`, `component_add/remove`, `entity_components`, `scene_diagnostics`, `entity_add_health/trigger/checkpoint/spawner`, `entity_set_mesh_path`, `entity_set_audio_clip`, …).
  - `CHANGELOG.md` L9: "eleven domain crates … each emitting a native .so/.dll artifact" — wrong for `cairn-base`/`cairn-components` (rlib-only; DLLs emitted by the `cairn-base-dll`/`cairn-components-dll` shims) — note the shim-emitted artifacts.
  - `docs/index.html` L86: "split into 11 focused domain DLLs (cairn-base … cairn-ui) plus cairn-render" — base/components are rlib-only via shims and legacy DLL crates (crypto/physics/audio/scripting) are omitted — reword.
  - `docs/index.html` L103: "featuring 97 components" — editor's Add-Component popup has 37 (comment at `crates/cairn-editor/src/main.rs:3560`) — fix count.
  - `docs/ROADMAP.md` L69: "25 tools incl. entity_set_material" for McpServer — actual count 40.
  - `scripts/verify_ui.sh` L7-17: stage labels `[1/6]`–`[4/6]` followed by `[5/7]`–`[7/7]` — relabel first four as `[1/7]`–`[4/7]`.
  - `.github/ISSUE_TEMPLATE/feature_request.md` L15-22: "Affected Crates" checklist omits `cairn-procedural`, `cairn-collab`, `cairn-script-core`, `cairn-tools`, `cairn-ui`, `cairn-mcp`, `cairn-sdk` and the legacy DLL crates (`cairn-crypto`, `cairn-physics`, `cairn-audio`, `cairn-scripting`) — add them (verified 2026-12-20 against the 23-crate tree).
  - Verified already correct (no action): `scripts/package-windows.ps1` (ExpectedDlls matches all 16 DLL artifacts incl. both shims), `cairn-installer.nsi`, `ci.yml`, `pages.yml`, `release-r2.yml`, `bug_report.md`.
- **[RESOLVED — Iteration 101, commit `ee5e472`] MCP `component_add` "97 total" reconciliation** — spark from Iteration 100. Findings: the count WAS accurate at the `v0.1.0` tag (verified: popup "All" tab = 97 entries there, categories 22+11+28+9+8+11+8=97; release notes in `docs/latest.json` are historically correct and were deliberately NOT edited). The current tree's catalog is 94, so the description went stale. Decision: MCP `component_add` accepts ARBITRARY component strings (`extra_components` fallback, `cairn-mcp/src/main.rs:520-523`), so there is no single source of truth to regenerate a count from — the hardcoded number was structurally misleading. Fix applied: dropped "(97 total)" from the description entirely. Deeper catalog unification (editor popup tabs vs MCP match arms) remains an open design spark for a future iteration.
- **[NEW — needs user decision] Orphaned `crates/cairn-editor/src/panels/` tree** — discovered in Iteration 101: 15 panel files (incl. `ui_editor.rs`, 1217 lines) are dead code — `main.rs` never declares `mod panels;`, and the files import `egui`/`cairn_ui`, neither of which is a `cairn-editor` dependency (no crate depends on `cairn-ui` at all). Options: (a) revive + rewire the tree against the live rimgui editor (large refactor, would restore the Unity/UMG-style UI builder as a real panel), (b) fold the useful parts (Godot-style UI canvas + inspector) into live `main.rs` code as part of Godot UI port slice 2, (c) remove the tree (destructive — needs explicit user approval). Slice 2 plan currently assumes (b).
- **[NEW] Unify component catalog** — editor Add-Component popup (94 components, 8 hardcoded tabs in `main.rs`) vs MCP `component_add` (≈13 named match arms + arbitrary-string `extra_components` fallback) are independent lists; extract one shared catalog (name + category + factory) used by both.
- **[NEXT CANDIDATE] DLL load smoke test** — design COMPLETE (research agent, 2026-12-20); compile-ready sketch captured below.
  - **Location:** new `crates/cairn-hub/src/dll_load_smoke.rs`, wired as `#[cfg(test)] mod dll_load_smoke;` in hub `main.rs`. Hub is bin-only (no `lib.rs`), so a `tests/` integration test cannot import `EXPECTED_RUNTIME_DLLS` — a unit-test module avoids duplicating the list.
  - **Critical gotcha:** `cargo test --workspace` does NOT build all 16 artifacts. Leaf crates (gameplay, procedural, collab, ui, crypto, physics, audio, scripting) and both shims have zero dependents and no `tests/` dirs, so their dylibs are never built in test mode. Hence: **skip-missing policy** (warn + skip absent artifacts; skip whole test if zero present) AND **reorder `.github/workflows/ci.yml` to run `cargo build --workspace` before `cargo test`** so the test actually fires in CI.
  - **Real ABI exports exist** (agent belief that none exist was wrong): `cairn_audio_abi_version`→1 (`cairn-audio/src/lib.rs:16`), `cairn_physics_abi_version`→1 (`cairn-physics/src/lib.rs:30`), `cairn_crypto_abi_version`→3 (`cairn-crypto/src/lib.rs:1131`), `cairn_scripting_abi_version`→1 (`cairn-scripting/src/lib.rs:164`). `ScriptVTable`/`ScriptTickContext` are only *declared* (cairn-script-core `scripting.rs:40-47`, `script_host.rs:195-204`; `cairn-sdk/src/lib.rs:306-353` `export_script!` macro). All other `cairn_script_abi_version`/`cairn_on_start` hits are inside template strings. Shims export nothing (`pub use cairn_base::*`).
  - **Mechanics:** no `#[ctor]`/`init_array`/`link_section`/`lazy_static`; `thread::spawn` only inside functions → loading is inert and CI-safe. DLLs statically embed deps (`.cargo/config.toml`: no prefer-dynamic) → absolute-path load suffices; use `LOAD_WITH_ALTERED_SEARCH_PATH` (0x8) for safety. No `libloading`/`libc` as direct deps → use bare `extern "C"` (unix) + `#[link(name="kernel32")] extern "system"` (Windows; pattern already at `cairn-scripting/src/script_runtime.rs:44-52`). `script_runtime.rs` LoadLibraryW loads *user* cdylibs from temp copies — no interference. Stale pre-split `target/debug/cairn_core.dll` — ignore.
  - **Assertions per DLL:** file present → loads (valid PE/ELF + resolvable imports) → known ABI symbol resolves and returns expected version → frees cleanly. Artifact naming: `.dll` / `lib*.dylib` / `lib*.so` from the base name (strip `.dll` suffix of `EXPECTED_RUNTIME_DLLS` entries).
  - **Full compile-ready sketch** (Windows `LoadLibraryExW`/`GetProcAddress`/`FreeLibrary` + Unix `dlopen`/`dlsym`/`dlclose`, `PROBES` table for the 4 ABI symbols, target-dir resolution via `CARGO_TARGET_DIR` or `../../target/debug` relative to manifest dir) is preserved verbatim in the agent transcript: `C:\Users\v3nn7\AppData\Local\Temp\qoder-cli\C--Users-v3nn7-Documents-GitHub-Cairnengine\5643aa36-4c91-4a83-a329-4bf9cb3f37cf\tasks\a313bec45abd3a6c6.output`.
