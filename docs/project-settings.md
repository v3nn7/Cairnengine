# Project Settings

Open a project, then choose **Edit > Project Settings**. This window edits settings shared with teammates, not your personal editor preferences. Choose a preset, edit values, then **Save and apply**. An edit does not touch the runtime or disk until saved; **Discard edits** restores the last applied values. **Reload saved settings** also picks up changes made outside this editor.

The versioned, UTF-8 `project-settings.json` lives beside `project.cairn`. Commit it with your game. Opening an old project creates no file and needs no manifest migration. Missing sections use engine defaults. A malformed file or unknown schema is reported and cannot be overwritten by the editor; fix it outside the editor and reload. The editor checks for outside changes before atomic replacement. Supported sidecar schemas: **1 and 2** (64 KiB maximum). Existing projects without a file or with v1 remain native with standard local diffuse defaults. Saving a nondefault desktop DRS or local diffuse option upgrades to v2; opening a project alone never migrates it. Full legacy minimal document:

```json
{"schema_version":1}
```

| Section | What it controls |
|---|---|
| Rendering | Performance disables temporal AA, local-light shadows, and reflection probes. Balanced keeps temporal AA and probes. Quality (default) enables all three, subject to normal renderer/adapter support. Used in the editor, desktop player and headless image capture. |
| Desktop Player DRS | OFF by default. Optional spatial DRS in the native desktop player only. 30â€“120 target GPU FPS budget (1000/FPS ms), minimum render scale 50â€“100% in 5-point steps. Maximum 100%. Unsupported timing/format falls back to native; editor viewport, captures and multiplayer join remain native. |
| Local diffuse GI | Standard local probe spacing 2 m (Fine=1 m); experimental diffuse sky bounce defaults OFF. Only affects supported authored irradiance volumes. Streamed pages retain their spacing. |
| Physics | Gravity and fixed ticks for simulated rigid bodies: 10–240 Hz; up to 16 catch-up steps. Does not override the separate character controller or articulation solver. |
| Audio | Master, music, sound-effect and UI bus gains, 0 to 1. Applied to editor playback and the offline mix. |
| Input | Look sensitivity and optional vertical inversion for game input; independent from camera navigation in the editor. Existing personal bindings are not rewritten. |
| Layers | Declares names for scene authoring; `Default` is reserved. Save a name, select an entity, choose **Assign to selection**, then save the scene. The assignment is undoable. These are names, not physics collision masks. |

Desktop build profiles live separately in `build-profiles.json`; choosing a graphics preset never changes the build target. The project's saved settings travel with the dependency-based PAK export and are read when its materialized project runs with `--project`. Standalone scenes do not load unrelated settings from the working directory.

## Example v2 settings

```json
{
  "schema_version": 2,
  "desktop_drs": { "enabled": true, "target_fps": 60, "min_percent": 65 },
  "local_diffuse": { "spacing_m": 1, "sky_bounce": true }
}
```

All omitted sections retain their engine defaults. Older engine binaries that only understand schema 1 cannot open a schema-2 sidecar; export with a compatible runtime. On desktop launch `--dynamic-resolution` explicitly enables DRS using the same project's budget and scale, while `--native-resolution` explicitly disables DRS. Without either override the saved project option controls the desktop player; neither flag changes the file.

## Scripting language selection

Scripting language is separate from this settings sidecar. The project manifest's `script_language` selects Rust or C# for authoring. Opening a legacy manifest without that field resolves to Rust; newly created projects select C#. This setting is not the rendering schema and does not rewrite existing script sources. Existing script host availability, trust gates and export validation still apply.
