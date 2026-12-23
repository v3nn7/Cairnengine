# Tidal Court
An entirely original, deterministic procedural study for Cairn water rendering.

Run from repository root:

```powershell
.\target\debug\cairn-app.exe --project examples/tidal-court --screenshot examples/tidal-court/preview.png
```

The single Water-tagged scene entity marks a 16 × 19.5 m surface at y=0. The sloped
sediment bed descends roughly 1.5 m; stone stairs, wet shelves, pebbles, reeds and
a submerged-to-exposed shoreline provide reflection, refraction and contact tests.
The GLB contains only original generated geometry and embedded tiled texture maps.
Regenerate the deterministic source with Python and Pillow: python examples/tidal-court/generate.py.
No external assets used. The existing pre-water Player may show the exposed bottom
instead of water; that is an honest dry composition reference, not a water renderer.

The visible non-rendered IrradianceVolume marker (16 x 8 x 18 m, centered at
[0, 2, 0]) defines a local sampling region for bounced light around the
bridge, banks, rocks and near water. It does not define or simulate water physics.
