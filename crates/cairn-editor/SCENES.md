# Editing scenes in Cairn Editor

Open a project from Cairn Hub, or run `cargo run -p cairn-editor -- --project PATH`. The current scene name is shown in the workspace bar; the status pill marks unsaved edits.

- Double-click a `.cairn` or `.cairn_scene.json` scene in the **Project** panel to switch. A project manifest is not a scene.
- **File → Open project entry scene** reopens the manifest's entry scene without changing the manifest. Opening a secondary scene never reassigns the project's startup level.
- **Ctrl+S** saves the active document, not always the entry scene. The editor asks before discarding unsaved edits when switching scenes or closing the window. Stop Play before saving.
- If the requested project or scene cannot be read, the editor shows **READ-ONLY RECOVERY**. It does not silently substitute and save a demo over the source file. For a valid manifest, repair the file and choose **Open project entry scene** or double-click another valid scene. If the manifest itself is broken, correct it and reopen the project.
- Without a project, the editor reopens `MainScene.cairn` in the working directory when present. A genuinely new working directory starts with the demo scene.

To open a particular project scene directly for review:

    cargo run -p cairn-editor -- --project examples/stone-arch --scene arch.cairn

`--scene` is a path relative to the project. Add `--screenshot OUTPUT.png` for the editor's existing rendered-capture-and-exit mode.

## Native workspace controls
In Scene, middle-drag to orbit around the view centre (F frames the selected object first). Shift + middle-drag pans; right-drag + WASD flies. Double-click an object in Hierarchy to frame it. These gestures do not move anything in Game view or change the scene. The Object inspector shows a rendered thumbnail and imported local bounds for available GLB meshes; **Show in Project** reveals the source in the browser.

The **Lighting** inspector reads the actual scene direction and palette. Noon, Sunset, and Night change both palette and sun direction. A change is made to the edit document, with undo for each preset or continuous lighting gesture. Save with Ctrl+S. Directions and palettes are read-only in Play and in protected recovery mode. Start directly in this inspector using `--lighting`, optionally with `--screenshot OUTPUT.png`.
