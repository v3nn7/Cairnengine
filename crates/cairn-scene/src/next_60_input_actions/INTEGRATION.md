# Input actions for play mode

This directory is self-contained and currently unregistered. A future integration can export `pub mod next_60_input_actions;` from `crates/cairn-scene/src/lib.rs`. The existing `cairn-scene` dependencies cover this module. No input backend, editor code, shared configuration, scene data or replay format changes are included.

## Host responsibilities

1. Keep one `Router` and one `Settings` per player. Load user preferences with `Settings::load_or_default(path)?` at startup. The default profile is `Profile::KeyboardMouse`. Select `Profile::Gamepad` explicitly when requested.
2. In `crates/cairn-editor/src/main.rs`, sample in `render_frame` before the `state.is_playing && !state.is_paused` block, including paused frames. Choose `Context::Ui` when the menu owns input and `Context::Gameplay` when play owns it. For text entry, leave editor shortcuts and text input with the editor. Skip simulation while the menu captures play input.
3. Translate `state.pressed_keys` from physical winit `KeyCode` values to stable names. For example, `KeyW` becomes `InputCode::key("W")`, `Space` becomes `InputCode::key("Space")` and `ArrowUp` becomes `InputCode::key("ArrowUp")`. Supply the full held set every tick, including custom keys. Pass `state.right_mouse_down` as `InputCode::mouse_button("Right")` and track left-button events as `"Left"`. Supply `state.mouse_delta.x/y` as `InputCode::mouse_axis("DeltaX")` and `"DeltaY"`. Consume deltas once and clear stale input on focus loss.
4. Supply both the keyboard/mouse `InputSnapshot` and the actual `cairn_base::gamepad::GamepadState`. Set `connected`, held buttons, raw sticks (+Y up) and analog triggers each tick. A disconnected pad yields neutral input. The current editor needs a device event source to populate this state.
5. The current keyboard handler exits Play on `Escape`. Preserve that shortcut by binding gameplay `pause` to `P` and UI `cancel` to another available key, or explicitly give the menu ownership of Escape. The editor also handles Ctrl shortcuts before play. Resolve ownership before forwarding input.

In the play branch, replace the direct `PlayInput` construction near `PlaySession::step` with the adapter. The example assumes a running session and an already populated snapshot. Handle menu transitions before stepping.

```rust
use cairn_scene::next_60_input_actions::{Context, Profile, Router, Settings};

let context = if menu_open { Context::Ui } else { Context::Gameplay };
let frame = router.sample(&settings, context, &keyboard_mouse, &pad);
if frame.just_pressed("pause") {
    menu_open = true;
} else if let Some(input) = frame.play_input(dt) {
    let events = session.step(&mut scene, input);
    // Retain the existing PlayEvent handling here.
} else if frame.just_pressed("cancel") {
    menu_open = false;
}
// UI code can read confirm, nav_x and nav_y from this same frame.
```

`play_input` returns `None` in UI. Digital inputs held across a context or profile switch must be released before reuse. Action edges are combined across alternative bindings. Analog axes remain continuous. Sample once per tick, then distribute the resulting frame. A complete press and release between samples requires host-side event buffering.

## Default controls

| Scope and action | Keyboard and mouse | Gamepad |
| --- | --- | --- |
| Gameplay `move_x`, `move_y` | A/D, S/W | Left stick and D-pad |
| Gameplay `jump`, `pause` | Space, Escape | South, Start |
| Gameplay `fire` | Left mouse | Right trigger |
| Gameplay `look_x`, `look_y` | Mouse deltas while `look` (right mouse) is held | Right stick, inverted Y |
| UI `nav_x`, `nav_y` | Arrow keys | Left stick and D-pad |
| UI `confirm`, `cancel` | Enter or left mouse, Escape | South, East or Start |

`Frame::axis` preserves analog movement. `PlayInput` exposes only boolean directions, so its adapter uses a threshold of 0.2 per filtered component. Jump fires on the press edge. Mouse look passes through unscaled pixel deltas. Gamepad look uses 600 delta units per second at full deflection, multiplied by `dt`. Pause, fire and UI controls remain available to the host through `held`, `just_pressed`, `just_released` and `axis`.

The radial filter uses raw sticks exactly once. The initial `DeadzoneConfig` has inner radius 0.15, outer radius 1.0 and exponent 1.0. `set_stick` validates the range and exponent. Axis bindings can add their own scalar dead zone, sensitivity and inversion. Trigger buttons also activate at analog values of 0.5 and above.

## Preferences and conflicts

Use a dedicated user path, for example `input-actions.json` in the user's project settings directory. JSON version 1 stores the active profile, four binding maps and the stick settings. Context and held inputs stay in memory. Only a missing file selects defaults. Invalid or oversized files (over 256 KiB) produce an error. Save explicitly after applying changes. `cairn_base::atomic_write` uses a sibling temporary file and rename. Have one writer per file.

```rust
use cairn_base::input_actions::{InputChord, InputCode};

let mut candidate = settings.clone();
candidate.edit(Profile::KeyboardMouse, Context::Gameplay, |map| {
    map.rebind_action("pause", InputChord::single(InputCode::key("P")))
})?;
candidate.save(&path)?;
settings = candidate;
```

Use `settings.map(profile, context)` for read-only access and native `find_chord_conflicts` or `find_axis_conflicts` for hints. `edit` commits only after the closure and validation both succeed. The native `RebindError::Conflict` is available via `anyhow::Error::downcast_ref`. The final validator also catches duplicates introduced by unchecked map operations, malformed chords, incompatible device types and a trigger reused as a button and an analog axis. For a complete preview, edit a clone as above. Use `unbind_action` to remove an action entirely.

Conflicts concern exact physical bindings within one profile and one context. More specific action chords win according to `InputBindingMap::matched_actions`. Composite axes are evaluated independently. Reusing South for gameplay jump and UI confirm is intentional.

## Isolated verification

From this directory, use Rust 2024 and a matching set of already compiled libraries. A small harness re-exports `PlayInput` from the cached `cairn_scene` rlib so tests exercise the real type. Populate `$rlibs` with a PowerShell hashtable keyed by the six names below, each pointing to its corresponding rlib. Include all transitive library and derive-macro output directories in `$dependencyDirs`. Use one compatible build, including `cairn_components`. The code below assumes a new, empty scratch directory.

```powershell
$work = New-Item -ItemType Directory -Path .verify
$env:TEMP = $work.FullName
$env:TMP = $work.FullName
$flags = @('--edition=2024', '--test', '-Dwarnings', '--crate-name', 'input60')
foreach ($dir in $dependencyDirs) { $flags += @('-L', "dependency=$dir") }
foreach ($name in 'cairn_base','cairn_scene','glam','serde','serde_json','anyhow') {
    $flags += @('--extern', "$name=$($rlibs[$name])")
}
'pub use cairn_scene::PlayInput; #[path="mod.rs"] pub mod next_60_input_actions;' |
    rustc @flags - -o .verify/input60_tests.exe
if ($LASTEXITCODE -eq 0) { & .\.verify\input60_tests.exe --test-threads=1 }
```

Run the snippet in a disposable PowerShell session to scope the temporary directory variables. The accompanying [diagnostic plot](CairnEngine_60_wejscie.png) uses simulated device states and actual router output. It sweeps 101 positive X positions with a configured 20% inner radius and tracks seven ticks across gameplay and UI. No editor window or physical device was used.
