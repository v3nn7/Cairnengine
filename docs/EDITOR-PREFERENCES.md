# Editor Preferences

Open **Edit → Preferences…**. These options belong to the current OS user, not the scene or team project. Changes preview immediately; **Save preferences** persists the current tabs and dock arrangement. **Reset this tab** restores only that tab in memory. Dirty-scene protection is always active.

- **General:** viewport grid, camera/light/audio and collaborator icons, asset tooltips and editor undo retention (10–500 snapshots; default 50).
- **Appearance & layout:** standard or high-contrast dark palette, compact widget spacing, splitter positions and dock order. To save a dragged layout, open Preferences afterward and click Save.
- **Navigation & shortcuts:** edit-camera fly/boost speed, vertical inversion, sensitivity, wheel zoom and right-button cursor capture. These do not change Play cameras. Click an editor binding, then press a letter, digit or F1–F12 (optionally with Ctrl and/or Shift). Escape cancels. Conflicts and reserved navigation keys are not reassigned. Play controls are shown separately and use their existing input-actions file.

The personal document is `editor-workspace-v1.json` in the user's `cairn-engine` configuration directory (`%APPDATA%` on Windows, `$XDG_CONFIG_HOME` or `~/.config` on Linux). Save is atomic. If the file cannot be parsed, a later schema is detected or there is no absolute config directory, the editor uses in-memory defaults and protects the original. Project Settings is a separate command.

For an offscreen screenshot of the actual editor window, run `cairn-editor --workspace preferences --screenshot <output.png>`.
