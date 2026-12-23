# Tide Gate

Two sandstone gates mark the entrance to a tidal basin. A flagstone causeway
leads past bronze tide marks and stepped basalt quays. Low, warm sunlight
catches the inner edge of the gate while cooler light fills the stone and water.

![Tide Gate rendered by Cairn Player at 1280 × 720](preview.png)

## Run in Cairn Player

From the repository root, use the existing Windows player.

```powershell
.\target\debug\cairn-app.exe --project examples/cairn-visual-showcase
```

Use **W/A/S/D** to move, **E/Q** to rise or descend, and hold the right mouse
button to look around. **Esc** closes the player.

Capture the same opening view with the player's built-in GPU render.

```powershell
$out = Join-Path $env:TEMP 'tide-gate.png'
.\target\debug\cairn-app.exe --project examples/cairn-visual-showcase --screenshot $out
```

## Scene assets

`assets/arch.glb` is a byte-for-byte copy of the [Stone Arch example model](../stone-arch/assets/arch.glb)
shipped with Cairn Editor 0.1.1. It includes the sandstone and bronze PBR textures.
The quays, tide gauge, flagstones and still-water surfaces use Cairn's built-in
meshes with scene-authored PBR materials. The manifest opens `tide-gate.cairn`.
