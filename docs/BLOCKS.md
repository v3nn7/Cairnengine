# Block scripts

Blocks are Cairn's Scratch-like way to script an object without writing code. They belong to the object, are saved in the scene and run the same way in editor Play, in the Player and in exported games. They need no compiler and no script trust.

## Make a script

1. Select an object in **Hierarchy** and open the **Visual** tab.
2. Click a yellow **Events** block, for example `when play starts`. A stack without one never runs.
3. Click more blocks: each one goes below the selected block, or into it if it is an empty loop. You can also drag them; a grey shadow shows where they will land.
4. Press **Play**, or Ctrl+P.

**Find a block** searches all categories. Hover a block in the palette to see what it does.

The buttons **Spin**, **Hover** and **Coin** add small ready scripts to start from.

| To | Do |
| --- | --- |
| Move a block and everything below it | Drag it |
| Take out a single block | Hold Ctrl and drag it |
| Change a number or text | Click it, type, press Enter |
| Put a value block into a field | Drop it on the field |
| Delete the selected block | Delete, or drop it on the palette |
| Copy, cut, paste, duplicate | Ctrl+C, Ctrl+X, Ctrl+V, Ctrl+D, or right-click |
| Undo, redo | Ctrl+Z, Ctrl+Y |
| Cancel a drag | Esc |
| Move the view | Drag the background, or use the wheel (Shift for sideways) |
| Zoom | Ctrl and the wheel; click the percentage to reset |
| Line up all scripts | **Tidy up** |

Copying takes the selected block with everything below it. The clipboard stays when you select another object, so scripts can be copied between objects.

Each drag is one step in Undo.

## How scripts run

- All scripts run at the same time. A loop runs one round per tick and there are always 60 ticks per second, so `forever` with `move 0.1 m` moves 6 m per second at any frame rate.
- Positions are the numbers shown in the Inspector, in meters. Objects move `forward` along their blue (+Z) side.
- Targets such as `touching ...` and `go to ...` take `player`, `myself`, an object's name or its tag. `player` is the main camera. If several objects match, the nearest one is used; `touching` accepts any of them.
- Variables are shared by all objects and start at 0 on every Play.
- `launch at` sets the speed of an object with a Rigidbody. Other motion blocks move the object directly, through walls too.
- `say` writes to the Console in the editor and to the log in the Player.
- Clones start with `when I start as a clone`. There can be 300 at a time.
- Division by zero and unreadable numbers count as 0. The player object cannot delete itself.

Everything changed during Play is undone when Play stops.

## Not available

Sounds, on-screen text, own blocks and lists are not implemented. Blocks do not run on the dedicated server.

The older node graph is still there under **Node graph** in the same tab. It edits the scene once when you press **Run on scene** and does not run in Play.
