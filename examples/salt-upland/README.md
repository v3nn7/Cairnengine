# Salt Upland

A small Cairn renderer reference, not a photograph or a finished landscape. Everything in this example is authored here: the glTF surface, the sedge mesh, four tileable colour/height maps and the saved placements. No downloaded or generated-by-AI assets are required. The normal project entry is `upland-sedge.cairn`.

* `upland-plain.cairn` draws the original glTF base material.
* `upland.cairn` uses the exact same geometry with four height-blended triplanar layers. The ramps and roughness values live in `materials/terrain/layers.json`.
* `upland-sedge.cairn` adds 175 grounded opaque sedge instances with individual wind phases. Use the same camera, wind settings and renderer for comparisons.

From the repository root, using a built Player:

    target/debug/cairn-app.exe --project examples/salt-upland/project.cairn --screenshot target/salt-upland.png

The renderer's `player_optics` example also supports controlled comparisons. Use the same `--pitch=-10` for both terrain files. Use `--pitch=-9 --time=0` and `--pitch=-9 --time=1` on the sedge scene to inspect movement without moving the camera. Running the generators is unnecessary for normal playback.
