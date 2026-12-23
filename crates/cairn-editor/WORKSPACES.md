# Native editor workspaces

Open a project with `cairn-editor --project <directory>`. File > Open project entry scene returns to the saved default scene. The workspaces below share the actual open scene, not separate demos.

| Workspace | What it edits |
| --- | --- |
| Scene | Move/rotate/scale on the selected entity. A drag creates one undo entry when released. Escape cancels it. View > Snap transform increments enables snapping. Collider wireframes and trigger volumes, when enabled, draw actual shapes; they are off by default. |
| Prefabs | Capture an entity hierarchy, instantiate it, inspect/apply/revert overrides. Save the scene first, then the prefab workspace sidecar. A scene must be saved inside the open project. |
| Materials | Edit the material graph for a built-in mesh; Apply writes PBR factors to that entity. Imported GLB source materials are not edited. Saving the editable graph is separate from saving the scene. |
| Visual | Author and save a visual graph. Run explicitly applies the validated result; stepping the same saved graph in Code does not apply it. |
| Code | Native DLLs run only after explicitly trusting this project for this session on Windows. Eligible script generations can be reloaded in Play. Stepping/breakpoints/locals apply to saved visual graphs, not native Rust stack frames. |
| Timeline (bottom dock) | Select an entity track, scrub, edit, add keys and preview. The editor preview does not replace the saved transform. Save the scene to persist edits. |
| Project (bottom dock) | Browse assets, preview models/images, and right-click a card to edit tags. Searches accept e.g. `in:project type:model`, `ext:png`, and `#stone`. Drag a GLB/glTF file into the editor to queue import; progress and cancellation are shown in Project. |
| Preferences > Input | Rebind supported keyboard actions in Play. Bindings are personal, not stored in a scene. Broken settings files are not overwritten. |
| File > Export saved project (.pak) | Package the saved manifest entry and referenced source files into a new directory under the project's export folder. This is distinct from the legacy encrypted bundle exporter. |

Save graph drafts before switching documents, entering Play or undoing scene history. Navigation paths without real editor runtime data and physical gamepad input are not represented as active features.

To capture native windows without disturbing the desktop: `python crates/cairn-editor/checks/workspace_renders.py` after building the editor. This uses temporary copies of the example assets and leaves originals unchanged.